use super::{
    Palette, button, detail, dialog_frame, heading, osc_error_message, validation_message,
};
use crate::{
    i18n::{Language, Text},
    osc::{
        self, Frame,
        custom::{self, Input, Kind, Rule, Stop},
    },
};
use egui::{self, Align, Context, DragValue, Id, Layout, RichText, ScrollArea, Ui};
use std::{net::SocketAddr, sync::mpsc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Measured,
    Estimated,
    Stopped,
}

impl Mode {
    fn label(self, language: Language) -> &'static str {
        match self {
            Self::Measured => language.text(Text::Measured),
            Self::Estimated => language.text(Text::Estimated),
            Self::Stopped => language.text(Text::Stopped),
        }
    }
}

enum TestStatus {
    Completed(Result<usize, osc::Error>),
    Unavailable,
}

pub(super) struct Editor {
    rules: Vec<Rule>,
    bpm: u16,
    average: u16,
    beat: bool,
    mode: Mode,
    test: Option<mpsc::Receiver<Result<usize, osc::Error>>>,
    status: Option<TestStatus>,
}

pub(super) enum ResultAction {
    Continue,
    Cancel,
    Apply(Vec<Rule>),
}

impl Editor {
    pub(super) fn new(rules: Vec<Rule>) -> Self {
        Self {
            rules,
            bpm: 127,
            average: 120,
            beat: true,
            mode: Mode::Measured,
            test: None,
            status: None,
        }
    }

    fn frame(&self) -> Frame {
        if self.mode == Mode::Stopped {
            return Frame::default();
        }
        Frame {
            bpm: self.bpm,
            average: self.average,
            beat: self.beat,
            measured: self.mode == Mode::Measured,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ctx: &Context,
        palette: &Palette,
        language: Language,
        width: f32,
        height: f32,
        target: Option<SocketAddr>,
        live_enabled: bool,
        send_test: impl Fn(SocketAddr, Vec<Rule>, Frame) -> mpsc::Receiver<Result<usize, osc::Error>>,
    ) -> ResultAction {
        if let Some(test) = &self.test {
            use mpsc::TryRecvError;
            match test.try_recv() {
                Ok(result) => {
                    self.status = Some(TestStatus::Completed(result));
                    self.test = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.status = Some(TestStatus::Unavailable);
                    self.test = None;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50))
                }
            }
        }

        let mut action = ResultAction::Continue;
        let modal = egui::Modal::new(Id::new("custom-osc-editor"))
            .frame(dialog_frame(palette))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.label(heading(language.text(Text::CustomFormatTitle), 20.0));
                ui.label(detail(&match target {
                    Some(target) => language.format(Text::CustomTarget, target),
                    None => language.text(Text::CustomTargetInvalid).into(),
                }));
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                ScrollArea::vertical()
                    .max_height((height - 123.0).max(120.0))
                    .show(ui, |ui| {
                        ui.add_space(8.0);
                        ui.label(heading(language.text(Text::OutgoingParameters), 15.0));
                        if self.rules.is_empty() {
                            ui.label(detail(language.text(Text::CustomHint)));
                        }
                        let mut remove = None;
                        let errors = custom::errors(&self.rules);
                        for (i, rule) in self.rules.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.group(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(heading(
                                            language.format(Text::ParameterIndex, i + 1),
                                            13.0,
                                        ));
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ui
                                                    .small_button(language.text(Text::Remove))
                                                    .clicked()
                                                {
                                                    remove = Some(i);
                                                }
                                            },
                                        );
                                    });
                                    let name = ui.label(language.text(Text::ParameterName));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut rule.name)
                                            .desired_width(ui.available_width())
                                            .hint_text(language.text(Text::ParameterExample)),
                                    )
                                    .labelled_by(name.id);
                                    if let Ok(name) = rule.name() {
                                        ui.label(
                                            RichText::new(format!(
                                                "{}/{name}",
                                                "/avatar/parameters"
                                            ))
                                            .monospace()
                                            .small(),
                                        );
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(language.text(Text::ParameterType));
                                        choice(ui, "type", &mut rule.kind, &Kind::ALL, Kind::label);
                                        if !Input::choices(rule.kind).contains(&rule.input) {
                                            rule.input = Input::choices(rule.kind)[0];
                                        }
                                        ui.label(language.text(Text::ParameterValue));
                                        choice(
                                            ui,
                                            "source",
                                            &mut rule.input,
                                            Input::choices(rule.kind),
                                            |input| input_label(input, language),
                                        );
                                    });
                                    match rule.input {
                                        Input::Map => {
                                            range(
                                                ui,
                                                Text::InputBpm,
                                                &mut rule.input_min,
                                                &mut rule.input_max,
                                                language,
                                            );
                                            range(
                                                ui,
                                                Text::OutputValue,
                                                &mut rule.output_min,
                                                &mut rule.output_max,
                                                language,
                                            );
                                            if rule.kind == Kind::Int {
                                                ui.label(detail(language.text(Text::RoundInt)));
                                            }
                                        }
                                        Input::Constant => fixed(
                                            ui,
                                            rule.kind,
                                            &mut rule.constant,
                                            &mut rule.constant_bool,
                                            language,
                                        ),
                                        _ => {}
                                    }
                                    egui::CollapsingHeader::new(language.text(Text::WhenStopped))
                                        .id_salt("when-stopped")
                                        .show(ui, |ui| {
                                            choice(
                                                ui,
                                                "stop",
                                                &mut rule.stop,
                                                &Stop::ALL,
                                                |stop| stop_label(stop, language),
                                            );
                                            if rule.stop == Stop::Fixed {
                                                fixed(
                                                    ui,
                                                    rule.kind,
                                                    &mut rule.stop_number,
                                                    &mut rule.stop_bool,
                                                    language,
                                                );
                                            }
                                        });
                                    if let Some(error) = errors[i] {
                                        ui.label(
                                            RichText::new(
                                                validation_message(error, language).as_ref(),
                                            )
                                            .color(palette.warning),
                                        );
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                        if let Some(i) = remove {
                            self.rules.remove(i);
                        }
                        if ui
                            .add_enabled(
                                self.rules.len() < custom::MAX_RULES,
                                egui::Button::new(language.text(Text::AddParameter)),
                            )
                            .clicked()
                        {
                            self.rules.push(Rule::default());
                        }
                        ui.separator();
                        ui.label(heading(language.text(Text::Preview), 15.0));
                        ui.horizontal_wrapped(|ui| {
                            choice(
                                ui,
                                "mode",
                                &mut self.mode,
                                &[Mode::Measured, Mode::Estimated, Mode::Stopped],
                                |mode| mode.label(language),
                            );
                            ui.add_enabled_ui(self.mode != Mode::Stopped, |ui| {
                                ui.add(
                                    DragValue::new(&mut self.bpm)
                                        .range(1..=65535)
                                        .suffix(" BPM"),
                                );
                                ui.label(language.text(Text::Average));
                                ui.add(DragValue::new(&mut self.average).suffix(" BPM"));
                                ui.checkbox(&mut self.beat, language.text(Text::BeatOn));
                            });
                        });
                        let frame = self.frame();
                        for rule in &self.rules {
                            if let (Ok(name), Ok(value)) =
                                (rule.name(), custom::preview(rule, frame))
                            {
                                let value = value
                                    .as_deref()
                                    .unwrap_or_else(|| language.text(Text::NoSend));
                                ui.label(
                                    RichText::new(format!(
                                        "{name}  {}  {value}",
                                        rule.kind.label()
                                    ))
                                    .monospace(),
                                );
                            }
                        }
                        ui.label(detail(language.text(Text::PreviewOnly)));
                        if live_enabled {
                            ui.label(detail(language.text(Text::TestHint)));
                        }
                        match &self.status {
                            Some(TestStatus::Completed(Ok(count))) => {
                                let text = if *count == 0 {
                                    Text::TestNoParameters
                                } else {
                                    Text::TestSent
                                };
                                ui.label(RichText::new(language.text(text)).color(palette.muted));
                            }
                            Some(TestStatus::Completed(Err(error))) => {
                                let summary = language.text(Text::TestFailed);
                                let reason = osc_error_message(error, language);
                                ui.label(
                                    RichText::new(format!("{summary}\n{reason}"))
                                        .color(palette.warning),
                                );
                            }
                            Some(TestStatus::Unavailable) => {
                                ui.label(
                                    RichText::new(language.text(Text::TestUnavailable))
                                        .color(palette.warning),
                                );
                            }
                            None => {}
                        }
                    });
                ui.separator();
                let valid = custom::validate(&self.rules).is_ok();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !live_enabled && target.is_some() && valid && self.test.is_none(),
                            egui::Button::new(language.text(Text::TestSend)),
                        )
                        .clicked()
                        && let Some(target) = target
                    {
                        self.status = None;
                        self.test = Some(send_test(target, self.rules.clone(), self.frame()));
                    }
                    if button(ui, language.text(Text::Cancel), false, palette).clicked() {
                        action = ResultAction::Cancel;
                    }
                    if ui
                        .add_enabled_ui(valid, |ui| {
                            button(ui, language.text(Text::Apply), true, palette)
                        })
                        .inner
                        .clicked()
                    {
                        let mut rules = self.rules.clone();
                        for rule in &mut rules {
                            rule.name = rule.name().unwrap().to_owned();
                        }
                        action = ResultAction::Apply(rules);
                    }
                });
            });
        if modal.should_close() && matches!(action, ResultAction::Continue) {
            ResultAction::Cancel
        } else {
            action
        }
    }
}

fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    selected: &mut T,
    options: &[T],
    label: impl Fn(T) -> &'static str,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*selected))
        .show_ui(ui, |ui| {
            for &option in options {
                ui.selectable_value(selected, option, label(option));
            }
        });
}

fn input_label(input: Input, language: Language) -> &'static str {
    language.text(match input {
        Input::Bpm => Text::CurrentBpm,
        Input::Average => Text::AverageBpm,
        Input::Units => Text::UnitsDigit,
        Input::Tens => Text::TensDigit,
        Input::Hundreds => Text::HundredsDigit,
        Input::Map => Text::MapBpm,
        Input::Active => Text::BpmActive,
        Input::Measured => Text::BpmMeasured,
        Input::Beat => Text::BeatToggle,
        Input::Constant => Text::FixedValue,
    })
}

fn stop_label(stop: Stop, language: Language) -> &'static str {
    language.text(match stop {
        Stop::Zero => Text::ResetValue,
        Stop::Fixed => Text::SendFixed,
        Stop::Keep => Text::KeepLast,
    })
}

fn range(ui: &mut Ui, label: Text, min: &mut f64, max: &mut f64, language: Language) {
    ui.horizontal_wrapped(|ui| {
        ui.label(language.text(label));
        let min_label = ui.label(language.text(Text::LowerBound));
        ui.add(DragValue::new(min).speed(0.01))
            .labelled_by(min_label.id);
        let max_label = ui.label(language.text(Text::UpperBound));
        ui.add(DragValue::new(max).speed(0.01))
            .labelled_by(max_label.id);
    });
}

fn fixed(ui: &mut Ui, kind: Kind, number: &mut f64, boolean: &mut bool, language: Language) {
    if kind == Kind::Bool {
        ui.checkbox(boolean, "true");
    } else {
        ui.horizontal(|ui| {
            let label = ui.label(language.text(Text::FixedValue));
            let speed = if kind == Kind::Int { 1.0 } else { 0.01 };
            ui.add(DragValue::new(number).speed(speed))
                .labelled_by(label.id);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_renders_in_a_regular_window_without_sending_preview() {
        let palette = super::super::theme::palette(crate::config::ColorTheme::White);
        let rule = Rule {
            name: "Heart/Measured".into(),
            kind: Kind::Bool,
            input: Input::Measured,
            ..Rule::default()
        };
        let mut editor = Editor::new(vec![rule]);
        for (mode, expected) in [
            (Mode::Measured, "true"),
            (Mode::Estimated, "false"),
            (Mode::Stopped, "false"),
        ] {
            editor.mode = mode;
            assert_eq!(
                custom::preview(&editor.rules[0], editor.frame())
                    .unwrap()
                    .as_deref(),
                Some(expected)
            );
            for language in Language::CHOICES
                .into_iter()
                .filter(|&l| l != Language::System)
            {
                let ctx = Context::default();
                super::super::configure(&ctx, language, Language::Japanese);
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(448.0, 872.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        let action = editor.show(
                            ctx,
                            palette,
                            language,
                            380.0,
                            700.0,
                            Some("127.0.0.1:9000".parse().unwrap()),
                            false,
                            |_, _, _| panic!("opening or previewing must not send OSC"),
                        );
                        assert!(matches!(action, ResultAction::Continue));
                    },
                );
                assert!(!output.shapes.is_empty(), "{language:?}");
            }
        }
    }
}
