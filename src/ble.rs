use crate::config::Device;
use tokio::sync::{mpsc, watch};

#[derive(Clone, PartialEq, Eq)]
pub struct Candidate {
    pub device: Device,
    pub heart_monitor: bool,
}

#[derive(Clone)]
pub struct Target {
    pub generation: u64,
    pub device: Device,
}

pub enum Event {
    Scan(Vec<Candidate>, Option<Error>),
    Linked(u64),
    Lost(u64, Error),
    Heart(u64, Option<u16>),
    Battery(u64, Option<u8>),
}

#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Error {
    #[cfg_attr(windows, allow(dead_code))]
    WindowsRequired,
    Native(String),
    Timeout,
    RadioOff,
    ServiceAccess(i32),
    CharacteristicAccess(i32),
    ServiceMissing,
    CharacteristicMissing,
    NotificationsUnsupported,
    NotificationsFailed(i32),
    NotificationsEnded,
    NotificationsInterrupted,
    ConnectionLost,
}

// Heart Rate Measurement: flags, 8- or 16-bit BPM, then optional fields.
fn heart_rate(bytes: &[u8]) -> Option<u16> {
    let flags = *bytes.first()?;
    if flags & 0b110 == 0b100 {
        return None;
    }
    let bpm = if flags & 1 == 0 {
        u16::from(*bytes.get(1)?)
    } else {
        u16::from_le_bytes([*bytes.get(1)?, *bytes.get(2)?])
    };
    (bpm > 0).then_some(bpm)
}

#[cfg(windows)]
pub use winrt::run;

#[cfg(not(windows))]
pub async fn run(
    mut target: watch::Receiver<Option<Target>>,
    mut scan: mpsc::Receiver<()>,
    events: mpsc::UnboundedSender<Event>,
) {
    loop {
        tokio::select! {
            Some(()) = scan.recv() => {
                let _ = events.send(Event::Scan(vec![], Some(Error::WindowsRequired)));
            }
            Ok(()) = target.changed() => {
                if let Some(target) = target.borrow().as_ref() {
                    let _ = events.send(Event::Lost(target.generation, Error::WindowsRequired));
                }
            }
            else => break,
        }
    }
}

#[cfg(windows)]
mod winrt {
    use super::*;
    use std::{collections::BTreeMap, future::IntoFuture, time::Duration};
    use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};
    use windows::{
        Devices::{
            Bluetooth::{
                Advertisement::{
                    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
                    BluetoothLEAdvertisementWatcherStatus, BluetoothLEScanningMode,
                },
                BluetoothAddressType, BluetoothCacheMode, BluetoothConnectionStatus,
                BluetoothLEDevice,
                GenericAttributeProfile::{
                    GattCharacteristic, GattCharacteristicProperties,
                    GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
                    GattDeviceService, GattValueChangedEventArgs,
                },
            },
            Enumeration::{DeviceInformation, DeviceInformationKind},
        },
        Foundation::{IPropertyValue, TypedEventHandler},
        Storage::Streams::DataReader,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        core::{GUID, HSTRING, Interface},
    };
    use windows_collections::IIterable;
    use windows_future::IAsyncOperation;

    impl From<windows::core::Error> for Error {
        fn from(error: windows::core::Error) -> Self {
            Self::Native(error.to_string())
        }
    }

    const fn service_uuid(id: u16) -> GUID {
        GUID::from_u128(0x00000000_0000_1000_8000_00805f9b34fb | ((id as u128) << 96))
    }

    const HEART_SERVICE: GUID = service_uuid(0x180d);
    const HEART_MEASUREMENT: GUID = service_uuid(0x2a37);
    const BATTERY_SERVICE: GUID = service_uuid(0x180f);
    const BATTERY_LEVEL: GUID = service_uuid(0x2a19);
    const ADDRESS: &str = "System.Devices.Aep.DeviceAddress";
    const RANDOM_ADDRESS: &str = "System.Devices.Aep.Bluetooth.Le.IsRandomAddress";

    struct Apartment;

    impl Drop for Apartment {
        fn drop(&mut self) {
            // The runtime remains on the thread that successfully called RoInitialize.
            unsafe { RoUninitialize() };
        }
    }

    pub async fn run(
        mut target: watch::Receiver<Option<Target>>,
        mut scan: mpsc::Receiver<()>,
        events: mpsc::UnboundedSender<Event>,
    ) {
        // This function runs on the service's dedicated current-thread Tokio runtime.
        let apartment = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map(|()| Apartment);
        let discovery = async {
            while scan.recv().await.is_some() {
                let (list, error) = match &apartment {
                    Ok(_) => discover().await,
                    Err(error) => (Vec::new(), Some(error.clone().into())),
                };
                let _ = events.send(Event::Scan(list, error));
            }
        };
        let connection = async {
            while target.changed().await.is_ok() {
                let current = target.borrow_and_update().clone();
                if let Some(current) = current {
                    let result = match &apartment {
                        Ok(_) => tokio::select! {
                            result = run_link(&current, &events) => result,
                            change = target.changed() => {
                                if change.is_err() {
                                    break;
                                }
                                // changed marks the new command seen. Process it on the next iteration.
                                target.mark_changed();
                                continue;
                            }
                        },
                        Err(error) => Err(error.clone().into()),
                    };
                    if let Err(error) = result {
                        let _ = events.send(Event::Lost(current.generation, error));
                    }
                }
            }
        };
        tokio::join!(discovery, connection);
    }

    async fn complete<T: windows::core::RuntimeType>(
        operation: windows::core::Result<IAsyncOperation<T>>,
        limit: Duration,
    ) -> Result<T, Error> {
        let operation = operation?;
        match timeout(limit, operation.clone().into_future()).await {
            Ok(result) => Ok(result?),
            Err(_) => {
                let _ = operation.Cancel();
                Err(Error::Timeout)
            }
        }
    }

    async fn discover() -> (Vec<Candidate>, Option<Error>) {
        let (paired, nearby) = tokio::join!(paired_devices(), advertisements());
        let mut devices = BTreeMap::new();
        for candidate in paired.iter().flatten() {
            devices.insert(candidate.device.address, candidate.clone());
        }
        for candidate in nearby.iter().flatten() {
            devices
                .entry(candidate.device.address)
                .and_modify(|known| known.heart_monitor |= candidate.heart_monitor)
                .or_insert_with(|| candidate.clone());
        }
        let mut devices: Vec<_> = devices.into_values().collect();
        devices.sort_by_key(|candidate| {
            (
                !candidate.heart_monitor,
                candidate.device.name.to_lowercase(),
            )
        });
        (devices, nearby.err().or_else(|| paired.err()))
    }

    async fn paired_devices() -> Result<Vec<Candidate>, Error> {
        let query = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
        let properties: IIterable<HSTRING> =
            vec![HSTRING::from(ADDRESS), HSTRING::from(RANDOM_ADDRESS)].into();
        let devices = complete(
            DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
                &query,
                &properties,
                DeviceInformationKind::AssociationEndpoint,
            ),
            Duration::from_secs(5),
        )
        .await?;
        Ok(devices
            .into_iter()
            .filter_map(|item| {
                let properties = item.Properties().ok()?;
                let address = properties
                    .Lookup(&HSTRING::from(ADDRESS))
                    .ok()?
                    .cast::<IPropertyValue>()
                    .ok()?
                    .GetString()
                    .ok()?
                    .to_string();
                let address = u64::from_str_radix(&address.replace([':', '-'], ""), 16).ok()?;
                let random_address = properties
                    .Lookup(&HSTRING::from(RANDOM_ADDRESS))
                    .ok()
                    .and_then(|value| value.cast::<IPropertyValue>().ok())
                    .and_then(|value| value.GetBoolean().ok())
                    .unwrap_or(false);
                let name = item.Name().ok()?.to_string();
                Some(Candidate {
                    heart_monitor: is_hw706(&name),
                    device: Device {
                        address,
                        random_address,
                        name,
                        paired_id: Some(item.Id().ok()?.to_string()),
                    },
                })
            })
            .collect())
    }

    fn is_hw706(name: &str) -> bool {
        name.to_ascii_uppercase().contains("HW706")
    }

    struct Watcher(BluetoothLEAdvertisementWatcher, i64);

    impl Drop for Watcher {
        fn drop(&mut self) {
            let _ = self.0.Stop();
            let _ = self.0.RemoveReceived(self.1);
        }
    }

    async fn advertisements() -> Result<Vec<Candidate>, Error> {
        let scan = || -> windows::core::Result<_> {
            let watcher = BluetoothLEAdvertisementWatcher::new()?;
            watcher.SetScanningMode(BluetoothLEScanningMode::Active)?;
            let discoveries =
                std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::<u64, Candidate>::new()));
            let callback = discoveries.clone();
            let token = watcher.Received(&TypedEventHandler::<
                BluetoothLEAdvertisementWatcher,
                BluetoothLEAdvertisementReceivedEventArgs,
            >::new(move |_, args| {
                if let Some(args) = args.as_ref()
                    && let Ok(address) = args.BluetoothAddress()
                    && let Ok(ad) = args.Advertisement()
                    && let Ok(mut devices) = callback.lock()
                {
                    let name = ad
                        .LocalName()
                        .map(|name| name.to_string())
                        .unwrap_or_default();
                    let heart_monitor = is_hw706(&name)
                        || ad
                            .ServiceUuids()
                            .is_ok_and(|ids| ids.into_iter().any(|id| id == HEART_SERVICE));
                    let candidate = devices.entry(address).or_insert_with(|| Candidate {
                        device: Device {
                            address,
                            random_address: args.BluetoothAddressType().ok()
                                == Some(BluetoothAddressType::Random),
                            name: String::new(),
                            paired_id: None,
                        },
                        heart_monitor: false,
                    });
                    candidate.heart_monitor |= heart_monitor;
                    if !name.is_empty() {
                        candidate.device.name = name;
                    }
                }
                Ok(())
            }))?;
            let watcher = Watcher(watcher, token);
            watcher.0.Start()?;
            Ok((watcher, discoveries))
        };
        let (watcher, discoveries) = scan()?;
        sleep(Duration::from_secs(3)).await;
        if watcher.0.Status().ok() == Some(BluetoothLEAdvertisementWatcherStatus::Aborted) {
            return Err(Error::RadioOff);
        }
        drop(watcher);
        let mut devices = discoveries.lock().expect("BLE discovery lock");
        Ok(std::mem::take(&mut *devices)
            .into_values()
            .filter(|candidate| candidate.heart_monitor)
            .collect())
    }

    struct Radio(BluetoothLEDevice);

    impl Drop for Radio {
        fn drop(&mut self) {
            let _ = self.0.Close();
        }
    }

    struct Service(GattDeviceService);

    impl Drop for Service {
        fn drop(&mut self) {
            let _ = self.0.Close();
        }
    }

    struct Subscription(GattCharacteristic, i64);

    impl Drop for Subscription {
        fn drop(&mut self) {
            let _ = self.0.RemoveValueChanged(self.1);
        }
    }

    async fn open(device: &Device) -> Result<Radio, Error> {
        if let Some(id) = &device.paired_id
            && let Ok(radio) = complete(
                BluetoothLEDevice::FromIdAsync(&HSTRING::from(id)),
                Duration::from_secs(5),
            )
            .await
        {
            return Ok(Radio(radio));
        }
        let kind = if device.random_address {
            BluetoothAddressType::Random
        } else {
            BluetoothAddressType::Public
        };
        let get_device = || {
            BluetoothLEDevice::FromBluetoothAddressWithBluetoothAddressTypeAsync(
                device.address,
                kind,
            )
        };
        if let Ok(radio) = complete(get_device(), Duration::from_secs(5)).await {
            return Ok(Radio(radio));
        }
        // WinRT requires a paired device or a recently received advertisement.
        advertisements().await?;
        complete(get_device(), Duration::from_secs(5))
            .await
            .map(Radio)
    }

    async fn characteristic(
        radio: &BluetoothLEDevice,
        service: GUID,
        uuid: GUID,
    ) -> Result<(Service, GattCharacteristic), Error> {
        let deadline = Duration::from_secs(7);
        let services = complete(
            radio.GetGattServicesForUuidWithCacheModeAsync(service, BluetoothCacheMode::Uncached),
            deadline,
        )
        .await?;
        let status = services.Status()?;
        if status != GattCommunicationStatus::Success {
            return Err(Error::ServiceAccess(status.0));
        }
        let service = Service(
            services
                .Services()
                .and_then(|services| services.GetAt(0))
                .map_err(|_| Error::ServiceMissing)?,
        );
        let chars = complete(
            service
                .0
                .GetCharacteristicsForUuidWithCacheModeAsync(uuid, BluetoothCacheMode::Cached),
            deadline,
        )
        .await?;
        let status = chars.Status()?;
        if status != GattCommunicationStatus::Success {
            return Err(Error::CharacteristicAccess(status.0));
        }
        let characteristic = chars
            .Characteristics()
            .and_then(|chars| chars.GetAt(0))
            .map_err(|_| Error::CharacteristicMissing)?;
        Ok((service, characteristic))
    }

    async fn poll_battery(
        radio: &BluetoothLEDevice,
        generation: u64,
        events: &mpsc::UnboundedSender<Event>,
    ) {
        loop {
            let value = async {
                let (_service, characteristic) =
                    characteristic(radio, BATTERY_SERVICE, BATTERY_LEVEL)
                        .await
                        .ok()?;
                let result = complete(
                    characteristic.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached),
                    Duration::from_secs(5),
                )
                .await
                .ok()?;
                if result.Status().ok()? != GattCommunicationStatus::Success {
                    return None;
                }
                let reader = DataReader::FromBuffer(&result.Value().ok()?).ok()?;
                reader.ReadByte().ok().filter(|&value| value <= 100)
            }
            .await;
            let _ = events.send(Event::Battery(generation, value));
            sleep(Duration::from_secs(60)).await;
        }
    }

    async fn run_link(target: &Target, events: &mpsc::UnboundedSender<Event>) -> Result<(), Error> {
        let radio = open(&target.device).await?;
        let (_service, characteristic) =
            characteristic(&radio.0, HEART_SERVICE, HEART_MEASUREMENT).await?;
        let properties = characteristic.CharacteristicProperties()?;
        let mode = if properties.contains(GattCharacteristicProperties::Notify) {
            GattClientCharacteristicConfigurationDescriptorValue::Notify
        } else if properties.contains(GattCharacteristicProperties::Indicate) {
            GattClientCharacteristicConfigurationDescriptorValue::Indicate
        } else {
            return Err(Error::NotificationsUnsupported);
        };
        let (notify, mut receive) = mpsc::channel(32);
        let token = characteristic.ValueChanged(&TypedEventHandler::<
            GattCharacteristic,
            GattValueChangedEventArgs,
        >::new(move |_, args| {
            if let Some(bpm) = args.as_ref().and_then(|args| {
                let data = args.CharacteristicValue().ok()?;
                let count = data.Length().ok()?.min(3) as usize;
                let reader = DataReader::FromBuffer(&data).ok()?;
                let mut bytes = [0; 3];
                reader.ReadBytes(&mut bytes[..count]).ok()?;
                (count >= 2).then(|| heart_rate(&bytes[..count]))
            }) {
                let _ = notify.try_send(bpm);
            }
            Ok(())
        }))?;
        let subscription = Subscription(characteristic, token);
        let status = complete(
            subscription
                .0
                .WriteClientCharacteristicConfigurationDescriptorAsync(mode),
            Duration::from_secs(8),
        )
        .await?;
        if status != GattCommunicationStatus::Success {
            return Err(Error::NotificationsFailed(status.0));
        }
        let _ = events.send(Event::Linked(target.generation));

        let monitor = async {
            let mut last = Instant::now();
            let mut poll = interval(Duration::from_secs(1));
            poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    value = receive.recv() => {
                        let Some(value) = value else { return Err(Error::NotificationsEnded); };
                        last = Instant::now();
                        let _ = events.send(Event::Heart(target.generation, value));
                    }
                    _ = poll.tick() => {
                        if last.elapsed() >= Duration::from_secs(12) {
                            return Err(Error::NotificationsInterrupted);
                        }
                        if last.elapsed() >= Duration::from_secs(2)
                            && radio.0.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Disconnected)
                        {
                            return Err(Error::ConnectionLost);
                        }
                    }
                }
            }
        };
        tokio::select! {
            result = monitor => result,
            () = poll_battery(&radio.0, target.generation, events) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::heart_rate;

    #[test]
    fn parses_both_bpm_encodings_and_rejects_zero_and_no_contact() {
        assert_eq!(heart_rate(&[0x00, 73]), Some(73));
        assert_eq!(heart_rate(&[0x17, 0x2c, 0x01, 0x34, 0x12]), Some(300));
        assert_eq!(heart_rate(&[0x04, 73]), None);
        assert_eq!(heart_rate(&[0x06, 0]), None);
        assert_eq!(heart_rate(&[0x01, 73]), None);
        assert_eq!(heart_rate(&[]), None);
    }
}
