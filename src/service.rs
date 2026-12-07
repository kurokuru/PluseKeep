use crate::{
    ble::{self, Candidate, Event, Target},
    config::{Config, Device, Settings},
    osc::{self, Frame, Output},
    pulse::{Point, Pulse, Reading},
};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tokio::{
    runtime::Builder,
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval},
};

#[derive(Clone, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Idle,
    Connecting,
    Linked,
    Retry(ble::Error),
    Disconnected(ble::Error),
}

#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    pub settings: Settings,
    pub devices: Vec<Candidate>,
    pub scan_error: Option<ble::Error>,
    pub config_error: Option<String>,
    pub scanning: bool,
    pub link: Link,
    pub device: Option<Device>,
    pub battery: Option<u8>,
    pub reading: Option<Reading>,
    pub points: Vec<Point>,
    pub osc: osc::Status,
}

pub enum Action {
    Scan,
    Connect(Device),
    Disconnect,
    Settings(Settings),
    ResetSettings,
    TestOsc {
        target: SocketAddr,
        rules: Vec<osc::custom::Rule>,
        frame: Frame,
        reply: std::sync::mpsc::Sender<Result<usize, osc::Error>>,
    },
    Shutdown,
}

pub struct Controller {
    commands: mpsc::UnboundedSender<Action>,
    snapshot: Arc<Mutex<Snapshot>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Controller {
    #[allow(dead_code)]
    pub fn start() -> std::io::Result<Self> {
        Self::start_with_wakeup(Arc::new(|| {}))
    }

    pub fn start_with_wakeup(on_update: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let config = Config::open()?;
        let (settings, config_error) = match config.load() {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error.to_string())),
        };
        let snapshot = Arc::new(Mutex::new(Snapshot {
            settings,
            config_error,
            ..Snapshot::default()
        }));
        let view = Arc::clone(&snapshot);
        let runtime = Builder::new_current_thread().enable_time().build()?;
        let (commands, actions) = mpsc::unbounded_channel();
        let worker = thread::Builder::new()
            .name("pulse-service".into())
            .spawn(move || {
                let (scan, scans) = mpsc::channel(1);
                let (target, targets) = watch::channel(None);
                let (event, events) = mpsc::unbounded_channel();
                let mut engine = Engine::new(view, config, scan, target, on_update);
                runtime.block_on(async {
                    tokio::select! {
                        () = engine.run(actions, events) => {},
                        () = ble::run(targets, scans, event) => {},
                    }
                });
            })?;
        Ok(Self {
            commands,
            snapshot,
            worker: Some(worker),
        })
    }

    pub fn send(&self, action: Action) {
        let _ = self.commands.send(action);
    }

    pub fn test_osc(
        &self,
        target: SocketAddr,
        rules: Vec<osc::custom::Rule>,
        frame: Frame,
    ) -> std::sync::mpsc::Receiver<Result<usize, osc::Error>> {
        let (reply, result) = std::sync::mpsc::channel();
        self.send(Action::TestOsc {
            target,
            rules,
            frame,
            reply,
        });
        result
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().expect("pulse snapshot lock").clone()
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.send(Action::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Engine {
    state: Snapshot,
    view: Arc<Mutex<Snapshot>>,
    config: Config,
    scan: mpsc::Sender<()>,
    target: watch::Sender<Option<Target>>,
    on_update: Arc<dyn Fn() + Send + Sync>,
    pulse: Pulse,
    output: Output,
    generation: u64,
    retry_at: Option<Instant>,
    phase: f64,
    beat: bool,
    previous_tick: Instant,
    next_publish: Instant,
}

impl Engine {
    fn new(
        view: Arc<Mutex<Snapshot>>,
        config: Config,
        scan: mpsc::Sender<()>,
        target: watch::Sender<Option<Target>>,
        on_update: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let state = view.lock().expect("pulse snapshot lock").clone();
        let now = Instant::now();
        Self {
            state,
            view,
            config,
            scan,
            target,
            on_update,
            pulse: Pulse::default(),
            output: Output::default(),
            generation: 0,
            retry_at: None,
            phase: 0.0,
            beat: false,
            previous_tick: now,
            next_publish: now,
        }
    }

    async fn run(
        &mut self,
        mut actions: mpsc::UnboundedReceiver<Action>,
        mut events: mpsc::UnboundedReceiver<Event>,
    ) {
        self.action(Action::Scan);
        if self.state.settings.auto_connect
            && let Some(device) = self.state.settings.device.clone()
        {
            self.connect(device);
        }
        let mut ticks = interval(Duration::from_millis(20));
        ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                action = actions.recv() => {
                    match action {
                        Some(Action::Shutdown) | None => break,
                        Some(action) => self.action(action),
                    }
                }
                Some(event) = events.recv() => self.event(event),
                _ = ticks.tick() => self.tick(),
            }
        }
        self.output.stop();
    }

    fn action(&mut self, action: Action) {
        match action {
            Action::Scan => {
                if !self.state.scanning && self.scan.try_send(()).is_ok() {
                    self.state.scanning = true;
                    self.state.scan_error = None;
                }
            }
            Action::Connect(device) => self.connect(device),
            Action::Disconnect => self.disconnect(),
            Action::Settings(mut settings) => {
                settings.device = self.state.settings.device.clone();
                if settings.auto_connect != self.state.settings.auto_connect {
                    if settings.auto_connect
                        && matches!(self.state.link, Link::Idle | Link::Disconnected(_))
                        && let Some(device) = settings.device.clone()
                    {
                        self.connect(device);
                    } else if !settings.auto_connect
                        && let Link::Retry(error) = &self.state.link
                    {
                        self.state.link = Link::Disconnected(error.clone());
                        self.retry_at = None;
                    }
                }
                self.state.settings = settings;
                self.save();
            }
            Action::ResetSettings => {
                let settings = Settings::default();
                match self.config.save(&settings) {
                    Ok(()) => {
                        self.state.config_error = None;
                        self.disconnect();
                        self.state.settings = settings;
                        self.tick();
                    }
                    Err(error) => self.state.config_error = Some(error.to_string()),
                }
            }
            Action::TestOsc {
                target,
                rules,
                frame,
                reply,
            } => {
                let result = if self.state.settings.osc_enabled {
                    Err(osc::Error::LiveOutputEnabled)
                } else {
                    self.output.stop();
                    osc::test_custom(target, &rules, frame)
                };
                let _ = reply.send(result);
            }
            Action::Shutdown => {}
        }
        self.publish();
    }

    fn connect(&mut self, device: Device) {
        if self
            .state
            .device
            .as_ref()
            .is_none_or(|current| current.address != device.address)
        {
            self.pulse = Pulse::default();
        }
        self.generation += 1;
        self.retry_at = None;
        self.state.link = Link::Connecting;
        self.state.battery = None;
        self.state.device = Some(device.clone());
        self.target.send_replace(Some(Target {
            generation: self.generation,
            device,
        }));
    }

    fn disconnect(&mut self) {
        self.generation += 1;
        self.retry_at = None;
        self.state.link = Link::Idle;
        self.state.device = None;
        self.state.battery = None;
        self.pulse = Pulse::default();
        self.target.send_replace(None);
    }

    fn save(&mut self) {
        self.state.config_error = self
            .config
            .save(&self.state.settings)
            .err()
            .map(|error| error.to_string());
    }

    fn event(&mut self, event: Event) {
        let now = Instant::now();
        match event {
            Event::Scan(devices, error) => {
                self.state.devices = devices;
                self.state.scan_error = error;
                self.state.scanning = false;
            }
            Event::Linked(generation) if generation == self.generation => {
                self.state.link = Link::Linked;
                if self.state.settings.device != self.state.device {
                    self.state.settings.device.clone_from(&self.state.device);
                    self.save();
                }
            }
            Event::Lost(generation, error) if generation == self.generation => {
                self.pulse.lose_signal(now);
                self.state.battery = None;
                self.state.link =
                    if self.state.settings.auto_connect && self.state.settings.device.is_some() {
                        self.retry_at = Some(now + Duration::from_secs(4));
                        Link::Retry(error)
                    } else {
                        Link::Disconnected(error)
                    };
            }
            Event::Heart(generation, value) if generation == self.generation => {
                if let Some(bpm) = value {
                    self.pulse.receive(now, bpm);
                } else {
                    self.pulse.lose_signal(now);
                }
            }
            Event::Battery(generation, value) if generation == self.generation => {
                self.state.battery = value
            }
            _ => return,
        }
        self.tick();
        self.publish();
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.retry_at.is_some_and(|time| now >= time)
            && let Some(device) = self.state.settings.device.clone()
        {
            self.connect(device);
        }
        let settings = &self.state.settings;
        self.pulse.tick(
            now,
            settings.simulate,
            settings.history_minutes,
            settings.timeout_minutes,
        );
        let elapsed = now
            .duration_since(self.previous_tick)
            .as_secs_f64()
            .min(0.25);
        self.previous_tick = now;
        let frame = if let Some(reading) = self.pulse.reading {
            self.phase += elapsed * f64::from(reading.bpm.min(255)) / 60.0;
            if self.phase >= 1.0 {
                self.phase %= 1.0;
                self.beat = !self.beat;
            }
            Frame {
                bpm: reading.bpm,
                average: self.pulse.average(now),
                beat: self.beat,
                measured: reading.source == crate::pulse::Source::Live,
            }
        } else {
            self.phase = 0.0;
            self.beat = false;
            Frame::default()
        };
        self.state.osc = self.output.tick(
            now,
            settings.osc_enabled,
            settings.osc_target,
            settings.osc_format,
            &settings.osc_custom,
            frame,
        );
        if now >= self.next_publish {
            self.next_publish = now + Duration::from_millis(120);
            self.publish();
        }
    }

    fn publish(&mut self) {
        self.state.reading = self.pulse.reading;
        self.state.points.clear();
        self.state.points.extend(self.pulse.points());
        let changed = {
            let mut view = self.view.lock().expect("pulse snapshot lock");
            if *view == self.state {
                false
            } else {
                *view = self.state.clone();
                true
            }
        };
        if changed {
            (self.on_update)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ColorTheme, i18n::Language, pulse::Source};

    #[test]
    fn custom_test_send_does_not_override_enabled_normal_output() {
        let listener = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let config = Config::at(std::env::temp_dir().join("unused-plus-keep-osc-test.json"));
        let view = Arc::new(Mutex::new(Snapshot::default()));
        let (scan, _) = mpsc::channel(1);
        let (target, _) = watch::channel(None);
        let mut engine = Engine::new(view, config, scan, target, Arc::new(|| {}));

        let run = |engine: &mut Engine| {
            let (reply, result) = std::sync::mpsc::channel();
            engine.action(Action::TestOsc {
                target: listener.local_addr().unwrap(),
                rules: vec![osc::custom::Rule {
                    name: "MyHeart".into(),
                    ..Default::default()
                }],
                frame: Frame {
                    bpm: 72,
                    ..Frame::default()
                },
                reply,
            });
            result.recv().unwrap()
        };
        assert!(run(&mut engine).is_err());
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.recv(&mut [0; 512]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        listener.set_nonblocking(false).unwrap();
        engine.state.settings.osc_enabled = false;
        assert!(run(&mut engine).unwrap() > 0);
        let mut buff = [0; 512];
        let received = listener.recv(&mut buff).unwrap();
        assert!(
            buff[..received]
                .windows(b"/avatar/parameters/MyHeart".len())
                .any(|w| w == b"/avatar/parameters/MyHeart")
        );
        assert!(engine.state.settings.osc_custom.is_empty());
    }

    #[test]
    fn reset_saves_defaults_and_ignores_events_from_the_old_connection() {
        let device = Device {
            address: 1,
            random_address: false,
            name: "Sensor".into(),
            paired_id: None,
        };
        let path =
            std::env::temp_dir().join(format!("plus-keep-reset-{}.json", std::process::id()));
        let config = Config::at(path.clone());
        let settings = Settings {
            language: Language::Korean,
            device: Some(device.clone()),
            auto_connect: false,
            simulate: false,
            history_minutes: 10,
            timeout_minutes: 15,
            osc_enabled: false,
            osc_target: "127.0.0.1:9010".parse().unwrap(),
            osc_format: crate::config::OscFormat::HrOsc,
            osc_custom: Vec::new(),
            color_theme: ColorTheme::Pink,
        };
        config.save(&settings).unwrap();
        let view = Arc::new(Mutex::new(Snapshot {
            settings,
            ..Snapshot::default()
        }));
        let (scan, _scans) = mpsc::channel(1);
        let (target, targets) = watch::channel(None);
        let mut engine = Engine::new(Arc::clone(&view), config, scan, target, Arc::new(|| {}));

        engine.action(Action::Connect(device));
        let generation = engine.generation;
        engine.event(Event::Linked(generation));
        engine.event(Event::Heart(generation, Some(76)));

        engine.action(Action::ResetSettings);
        engine.event(Event::Linked(generation));
        engine.event(Event::Heart(generation, Some(77)));
        engine.event(Event::Lost(
            generation,
            ble::Error::Native("Signal lost".into()),
        ));

        assert_eq!(engine.config.load().unwrap(), Settings::default());
        assert!(targets.borrow().is_none());
        assert!(engine.retry_at.is_none());
        let snapshot = view.lock().unwrap();
        assert_eq!(snapshot.settings, Settings::default());
        assert!(snapshot.config_error.is_none());
        assert!(matches!(snapshot.link, Link::Idle));
        assert!(snapshot.device.is_none());
        assert!(snapshot.reading.is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn automatic_reconnect_uses_the_last_successful_device() {
        let device = |address| Device {
            address,
            random_address: false,
            name: format!("Sensor {address}"),
            paired_id: None,
        };
        let registered = device(1);
        let attempted = device(2);
        let path =
            std::env::temp_dir().join(format!("plus-keep-reconnect-{}.json", std::process::id()));
        let config = Config::at(path.clone());
        let settings = Settings {
            osc_enabled: false,
            ..Settings::default()
        };
        config.save(&settings).unwrap();
        let view = Arc::new(Mutex::new(Snapshot {
            settings,
            ..Snapshot::default()
        }));
        let (scan, _scans) = mpsc::channel(1);
        let (target, targets) = watch::channel(None);
        let mut engine = Engine::new(view, config, scan, target, Arc::new(|| {}));

        engine.action(Action::Connect(attempted.clone()));
        engine.event(Event::Lost(
            engine.generation,
            ble::Error::Native("Connection failed".into()),
        ));
        assert!(matches!(engine.state.link, Link::Disconnected(_)));
        assert!(engine.retry_at.is_none());
        assert_eq!(engine.config.load().unwrap().device, None);

        engine.action(Action::Connect(registered.clone()));
        engine.event(Event::Linked(engine.generation));
        assert_eq!(
            engine.config.load().unwrap().device,
            Some(registered.clone())
        );

        let mut settings = engine.state.settings.clone();
        settings.auto_connect = false;
        engine.action(Action::Settings(settings));
        engine.event(Event::Heart(engine.generation, Some(76)));
        engine.event(Event::Lost(
            engine.generation,
            ble::Error::Native("Signal lost".into()),
        ));
        assert_eq!(engine.state.reading.unwrap().source, Source::Estimated);
        engine.action(Action::Disconnect);
        assert_eq!(engine.state.reading, None);
        assert!(targets.borrow().is_none());
        assert_eq!(engine.state.settings.device.as_ref(), Some(&registered));

        engine.action(Action::Connect(attempted.clone()));
        engine.event(Event::Lost(
            engine.generation,
            ble::Error::Native("Connection failed".into()),
        ));
        assert!(matches!(engine.state.link, Link::Disconnected(_)));
        let mut settings = engine.state.settings.clone();
        settings.auto_connect = true;
        engine.action(Action::Settings(settings));
        assert_eq!(targets.borrow().as_ref().unwrap().device, registered);

        engine.action(Action::Connect(attempted.clone()));
        let failed_generation = engine.generation;
        engine.event(Event::Lost(
            failed_generation,
            ble::Error::Native("Connection failed".into()),
        ));
        assert!(matches!(engine.state.link, Link::Retry(_)));
        engine.retry_at = Some(Instant::now());
        engine.tick();
        assert_eq!(targets.borrow().as_ref().unwrap().device, registered);
        engine.event(Event::Linked(failed_generation));
        assert_eq!(
            engine.config.load().unwrap().device.as_ref(),
            Some(&registered)
        );

        engine.action(Action::Connect(attempted.clone()));
        assert_eq!(engine.config.load().unwrap().device, Some(registered));
        engine.event(Event::Linked(engine.generation));
        assert_eq!(engine.config.load().unwrap().device, Some(attempted));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn wakeup_callback_only_fires_when_snapshot_changes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let path =
            std::env::temp_dir().join(format!("plus-keep-wakeup-{}.json", std::process::id()));
        let config = Config::at(path);
        let settings = Settings {
            osc_enabled: false,
            ..Settings::default()
        };
        let view = Arc::new(Mutex::new(Snapshot {
            settings,
            ..Snapshot::default()
        }));
        let (scan, _scans) = mpsc::channel(1);
        let (target, _targets) = watch::channel(None);
        let wakeups = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakeups);
        let mut engine = Engine::new(
            view,
            config,
            scan,
            target,
            Arc::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            }),
        );

        engine.publish();
        assert_eq!(wakeups.load(Ordering::Relaxed), 0);
        engine.event(Event::Heart(engine.generation, Some(72)));
        assert_eq!(wakeups.load(Ordering::Relaxed), 1);
        engine.publish();
        assert_eq!(wakeups.load(Ordering::Relaxed), 1);
    }
}
