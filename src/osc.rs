use crate::config::OscFormat;
use std::{
    io,
    net::{SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

pub mod custom;
use custom::Rule;

const PREFIX: &str = "/avatar/parameters/";
const VRCOSC_PREFIX: &str = "VRCOSC/Heartrate/";
const HR_OSC_MAX_BPM: f32 = 200.0;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Frame {
    pub bpm: u16,
    pub average: u16,
    pub beat: bool,
    pub measured: bool,
}

#[derive(Clone, Copy)]
enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
}

fn bind(target: SocketAddr) -> io::Result<UdpSocket> {
    UdpSocket::bind(if target.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
}

fn packet(frame: Frame, format: OscFormat) -> Vec<u8> {
    let bpm = i32::from(frame.bpm.min(255));
    let active = bpm != 0;
    let vrcosc_values = [
        ("Value", Value::Int(bpm)),
        ("Normalised", Value::Float((bpm as f32 / 240.0).min(1.0))),
        ("Average", Value::Int(i32::from(frame.average.min(255)))),
        ("Units", Value::Float((bpm % 10) as f32 / 10.0)),
        ("Tens", Value::Float((bpm / 10 % 10) as f32 / 10.0)),
        ("Hundreds", Value::Float((bpm / 100) as f32 / 10.0)),
        ("Beat", Value::Bool(active && frame.beat)),
        ("Connected", Value::Bool(active)),
        ("Enabled", Value::Bool(active)),
    ];
    let hr_osc_values = [
        (
            "hr_percent",
            Value::Float((bpm as f32 / HR_OSC_MAX_BPM).min(1.0)),
        ),
        ("hr_connected", Value::Bool(active)),
    ];
    let (namespace, values): (&str, &[(&str, Value)]) = match format {
        OscFormat::Vrcosc => (VRCOSC_PREFIX, &vrcosc_values),
        OscFormat::HrOsc => ("", &hr_osc_values),
        OscFormat::Custom => unreachable!("custom packets use their own rules"),
    };
    bundle(namespace, values.iter().copied())
}

fn bundle<'a>(namespace: &str, values: impl IntoIterator<Item = (&'a str, Value)>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(512);
    bytes.extend_from_slice(b"#bundle\0");
    bytes.extend_from_slice(&1_u64.to_be_bytes());
    for (name, value) in values {
        let length_at = bytes.len();
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(PREFIX.as_bytes());
        bytes.extend_from_slice(namespace.as_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.resize((bytes.len() + 4) & !3, 0);
        match value {
            Value::Bool(true) => bytes.extend_from_slice(b",T\0\0"),
            Value::Bool(false) => bytes.extend_from_slice(b",F\0\0"),
            Value::Int(value) => {
                bytes.extend_from_slice(b",i\0\0");
                bytes.extend_from_slice(&value.to_be_bytes());
            }
            Value::Float(value) => {
                bytes.extend_from_slice(b",f\0\0");
                bytes.extend_from_slice(&value.to_be_bytes());
            }
        }
        let length = (bytes.len() - length_at - 4) as i32;
        bytes[length_at..length_at + 4].copy_from_slice(&length.to_be_bytes());
    }
    bytes
}

fn custom_packet(rules: &[Rule], frame: Frame) -> Vec<u8> {
    bundle(
        "",
        rules
            .iter()
            .filter_map(|rule| Some((rule.name().ok()?, rule.value(frame)?))),
    )
}

pub fn test_custom(target: SocketAddr, rules: &[Rule], frame: Frame) -> Result<usize, Error> {
    custom::validate(rules).map_err(Error::InvalidRules)?;
    let bytes = custom_packet(rules, frame);
    if bytes.len() == 16 {
        return Ok(0);
    }
    Ok(bind(target)?.send_to(&bytes, target)?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidRules(custom::ValidationError),
    LiveOutputEnabled,
    Io(String),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Waiting,
    Paused,
    Sending,
    Error(Error),
}

#[derive(Default)]
pub struct Output {
    session: Option<Session>,
    last: Option<(Instant, Frame)>,
    retry_at: Option<Instant>,
    status: Status,
}

struct Session {
    target: SocketAddr,
    format: OscFormat,
    rules: Vec<Rule>,
    socket: UdpSocket,
}

impl Session {
    fn send(&self, frame: Frame) -> io::Result<()> {
        let bytes = if self.format == OscFormat::Custom {
            custom_packet(&self.rules, frame)
        } else {
            packet(frame, self.format)
        };
        if bytes.len() > 16 {
            self.socket.send_to(&bytes, self.target)?;
        }
        Ok(())
    }
}

impl Output {
    pub fn tick(
        &mut self,
        now: Instant,
        enabled: bool,
        target: SocketAddr,
        format: OscFormat,
        rules: &[Rule],
        frame: Frame,
    ) -> Status {
        let rules = if format == OscFormat::Custom {
            rules
        } else {
            &[]
        };
        if self.session.as_ref().is_some_and(|previous| {
            !enabled
                || previous.target != target
                || previous.format != format
                || previous.rules != rules
        }) {
            self.stop();
        }
        if !enabled {
            return Status::Paused;
        }
        if frame.bpm == 0
            && (self.last.is_none()
                || (format == OscFormat::Custom
                    && self.last.is_some_and(|(_, previous)| previous.bpm == 0)))
        {
            return Status::Waiting;
        }
        if self.retry_at.is_some_and(|retry| now < retry) {
            return self.status.clone();
        }
        if self.last.is_none_or(|(time, previous)| {
            frame != previous || now.duration_since(time) >= Duration::from_secs(1)
        }) {
            match self.send(target, format, rules, frame) {
                Ok(()) => {
                    self.last = Some((now, frame));
                    self.retry_at = None;
                    self.status = Status::Sending;
                }
                Err(error) => {
                    self.retry_at = Some(now + Duration::from_secs(1));
                    self.status = Status::Error(error);
                }
            }
        }
        if frame.bpm == 0 && matches!(self.status, Status::Sending) {
            Status::Waiting
        } else {
            self.status.clone()
        }
    }

    fn send(
        &mut self,
        target: SocketAddr,
        format: OscFormat,
        rules: &[Rule],
        frame: Frame,
    ) -> Result<(), Error> {
        if self.session.is_none() {
            if format == OscFormat::Custom {
                custom::validate(rules).map_err(Error::InvalidRules)?;
            }
            let socket = bind(target)?;
            socket.set_nonblocking(true)?;
            self.session = Some(Session {
                target,
                format,
                rules: rules.to_vec(),
                socket,
            });
        }
        Ok(self.session.as_ref().unwrap().send(frame)?)
    }

    pub fn stop(&mut self) {
        if let Some(session) = self.session.take()
            && self.last.is_some_and(|(_, frame)| frame.bpm > 0)
        {
            let _ = session.send(Frame::default());
        }
        self.last = None;
        self.retry_at = None;
        self.status = Status::Waiting;
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_carries_the_beko_input_and_typed_vrcosc_parameters() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut output = Output::default();
        let frame = Frame {
            bpm: 127,
            average: 120,
            beat: true,
            measured: true,
        };
        assert!(matches!(
            output.tick(
                Instant::now(),
                true,
                listener.local_addr().unwrap(),
                OscFormat::Vrcosc,
                &[],
                frame
            ),
            Status::Sending
        ));

        let mut buffer = [0; 1024];
        let count = listener.recv(&mut buffer).unwrap();
        assert_eq!(&buffer[..16], b"#bundle\0\0\0\0\0\0\0\0\x01");
        let mut rest = &buffer[16..count];
        let mut messages = std::collections::BTreeMap::new();
        while !rest.is_empty() {
            let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            let message = &rest[4..4 + length];
            let null = message.iter().position(|byte| *byte == 0).unwrap();
            let address = std::str::from_utf8(&message[..null]).unwrap();
            messages.insert(
                address
                    .strip_prefix("/avatar/parameters/VRCOSC/Heartrate/")
                    .unwrap(),
                &message[(null + 4) & !3..],
            );
            rest = &rest[4 + length..];
        }
        assert_eq!(messages.len(), 9);
        assert_eq!(messages["Value"], b",i\0\0\0\0\0\x7f");
        assert_eq!(messages["Average"], b",i\0\0\0\0\0\x78");
        assert_eq!(messages["Enabled"], b",T\0\0");
        assert_eq!(messages["Connected"], b",T\0\0");
        assert_eq!(messages["Beat"], b",T\0\0");
        for (name, expected) in [
            ("Normalised", 127.0 / 240.0),
            ("Units", 0.7),
            ("Tens", 0.2),
            ("Hundreds", 0.1),
        ] {
            assert_eq!(&messages[name][..4], b",f\0\0");
            assert_eq!(
                f32::from_be_bytes(messages[name][4..].try_into().unwrap()),
                expected
            );
        }

        assert!(matches!(
            output.tick(
                Instant::now(),
                false,
                listener.local_addr().unwrap(),
                OscFormat::Vrcosc,
                &[],
                frame
            ),
            Status::Paused
        ));
        let count = listener.recv(&mut buffer).unwrap();
        assert_eq!(
            &buffer[..count],
            packet(Frame::default(), OscFormat::Vrcosc)
        );
    }

    fn receive_messages(listener: &UdpSocket) -> std::collections::BTreeMap<String, Vec<u8>> {
        let mut bytes = [0; 1024];
        let count = listener.recv(&mut bytes).unwrap();
        assert_eq!(&bytes[..16], b"#bundle\0\0\0\0\0\0\0\0\x01");
        let mut rest = &bytes[16..count];
        let mut decoded = std::collections::BTreeMap::new();
        while !rest.is_empty() {
            let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            let msg = &rest[4..4 + size];
            let end = msg.iter().position(|&b| b == 0).unwrap();
            let padded = (end + 4) & !3;
            assert!(msg[end..padded].iter().all(|&b| b == 0));
            let name = std::str::from_utf8(&msg[..end]).unwrap().to_string();
            assert!(decoded.insert(name, msg[padded..].to_vec()).is_none());
            rest = &rest[4 + size..];
        }
        decoded
    }

    #[test]
    fn custom_wire_values_preview_and_stop_rules_match() {
        use custom::{Input, Kind, Stop};
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let target = listener.local_addr().unwrap();
        let rules = vec![
            Rule {
                name: "Heart/BPM".into(),
                stop: Stop::Fixed,
                stop_number: 42.0,
                ..Rule::default()
            },
            Rule {
                name: "/avatar/parameters/Heart/Level".into(),
                kind: Kind::Float,
                input: Input::Map,
                ..Rule::default()
            },
            Rule {
                name: "Heart/Measured".into(),
                kind: Kind::Bool,
                input: Input::Measured,
                stop: Stop::Keep,
                ..Rule::default()
            },
        ];
        let now = Instant::now();
        let frame = Frame {
            bpm: 127,
            average: 110,
            beat: true,
            measured: false,
        };
        assert_eq!(
            custom::preview(&rules[1], frame).unwrap().as_deref(),
            Some("0.635000")
        );
        assert!(test_custom(target, &rules, frame).unwrap() > 0);
        let expected = receive_messages(&listener);
        assert_eq!(expected.len(), 3);
        assert_eq!(
            expected["/avatar/parameters/Heart/BPM"],
            b",i\0\0\0\0\0\x7f"
        );
        assert_eq!(expected["/avatar/parameters/Heart/Measured"], b",F\0\0");
        let level = &expected["/avatar/parameters/Heart/Level"];
        assert_eq!(&level[..4], b",f\0\0");
        assert_eq!(&level[4..], &0.635_f32.to_be_bytes());

        let mut output = Output::default();
        assert!(matches!(
            output.tick(now, true, target, OscFormat::Custom, &rules, frame),
            Status::Sending
        ));
        assert_eq!(expected, receive_messages(&listener));
        let mut changed = rules.clone();
        changed[0].name = "Heart/Updated".into();
        assert!(matches!(
            output.tick(now, true, target, OscFormat::Custom, &changed, frame),
            Status::Sending
        ));
        let cleanup = receive_messages(&listener);
        assert_eq!(cleanup.len(), 2);
        assert_eq!(cleanup["/avatar/parameters/Heart/BPM"], b",i\0\0\0\0\0\x2a");
        assert_eq!(cleanup["/avatar/parameters/Heart/Level"], b",f\0\0\0\0\0\0");
        assert!(receive_messages(&listener).contains_key("/avatar/parameters/Heart/Updated"));
        assert!(matches!(
            output.tick(
                now,
                true,
                target,
                OscFormat::Custom,
                &changed,
                Frame::default()
            ),
            Status::Waiting
        ));
        let stopped = receive_messages(&listener);
        assert_eq!(stopped.len(), 2);
        assert!(stopped.contains_key("/avatar/parameters/Heart/Updated"));
        assert!(
            custom::preview(&rules[2], Frame::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn custom_rejects_duplicate_and_invalid_addresses_and_ranges() {
        use custom::{Input, Kind};
        let good = Rule {
            name: "Heart/BPM".into(),
            ..Rule::default()
        };
        let duplicate = Rule {
            name: format!("{PREFIX}Heart/BPM"),
            ..Rule::default()
        };
        assert!(custom::validate(&[good, duplicate]).is_err());
        for name in ["/input/Jump", "Heart/*", "Heart//BPM", "Heart/ bpm", ""] {
            assert!(
                custom::validate(&[Rule {
                    name: name.into(),
                    ..Rule::default()
                }])
                .is_err()
            );
        }
        let bad_range = Rule {
            name: "X".into(),
            input: Input::Map,
            input_min: 2.0,
            input_max: 2.0,
            ..Rule::default()
        };
        assert!(custom::validate(&[bad_range]).is_err());
        let descending = Rule {
            name: "X".into(),
            kind: Kind::Float,
            input: Input::Map,
            output_min: 1.0,
            output_max: -1.0,
            ..Rule::default()
        };
        assert_eq!(
            custom::preview(
                &descending,
                Frame {
                    bpm: 250,
                    ..Frame::default()
                }
            )
            .unwrap()
            .as_deref(),
            Some("-1.000000")
        );
    }

    #[test]
    fn loopback_switches_format_immediately_and_clears_the_previous_output() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let target = listener.local_addr().unwrap();
        let mut output = Output::default();
        let now = Instant::now();
        let frame = Frame {
            bpm: 127,
            average: 120,
            beat: true,
            measured: true,
        };

        assert!(matches!(
            output.tick(now, true, target, OscFormat::Vrcosc, &[], frame),
            Status::Sending
        ));
        let messages = receive_messages(&listener);
        assert_eq!(messages.len(), 9);
        assert_eq!(messages["/avatar/parameters/VRCOSC/Heartrate/Value"], b",i\0\0\0\0\0\x7f");

        assert!(matches!(
            output.tick(now, true, target, OscFormat::HrOsc, &[], frame),
            Status::Sending
        ));
        let cleared = receive_messages(&listener);
        assert_eq!(cleared.len(), 9);
        assert_eq!(cleared["/avatar/parameters/VRCOSC/Heartrate/Value"], b",i\0\0\0\0\0\0");

        let messages = receive_messages(&listener);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages["/avatar/parameters/hr_connected"], b",T\0\0");
        let percent = &messages["/avatar/parameters/hr_percent"];
        assert_eq!(&percent[..4], b",f\0\0");
        assert_eq!(&percent[4..], &0.635_f32.to_be_bytes());

        let high = Frame { bpm: 220, ..frame };
        assert!(matches!(
            output.tick(now, true, target, OscFormat::HrOsc, &[], high),
            Status::Sending
        ));
        let messages = receive_messages(&listener);
        let percent = &messages["/avatar/parameters/hr_percent"];
        assert_eq!(&percent[..4], b",f\0\0");
        assert_eq!(&percent[4..], &1.0_f32.to_be_bytes());

        assert!(matches!(
            output.tick(now, false, target, OscFormat::HrOsc, &[], high),
            Status::Paused
        ));
        let cleared = receive_messages(&listener);
        assert_eq!(cleared.len(), 2);
        assert_eq!(cleared["/avatar/parameters/hr_connected"], b",F\0\0");
        assert_eq!(cleared["/avatar/parameters/hr_percent"], b",f\0\0\0\0\0\0");
    }
}
