use crate::{
    audio::{AudioControls, AudioStreams},
    config::{InputMode, Provider, Settings},
    history::MemoryMessage,
    protocol::{self, Event, Incoming},
};
use connection::run_connection;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self as std_mpsc, Sender},
        Arc,
    },
    thread,
};
use tokio::sync::mpsc;

pub enum Command {
    Stop,
    Mute(bool),
    Talk(bool),
    Screen(ScreenInput),
}

pub struct ScreenInput {
    pub jpeg: Vec<u8>,
    pub note: Option<String>,
    pub active: Arc<AtomicBool>,
    pub result: Sender<bool>,
}

pub struct Session {
    commands: mpsc::UnboundedSender<Command>,
    pub audio: AudioControls,
    pub screen_supported: bool,
}
impl Session {
    pub fn start(
        settings: Settings,
        key: String,
        history: Vec<MemoryMessage>,
        events: Sender<Event>,
    ) -> Self {
        let (commands, receiver) = mpsc::unbounded_channel();
        let audio = AudioControls::new(settings.speed).configure_input(
            settings.input_mode == InputMode::PushToTalk,
            settings
                .noise_gate_enabled
                .then_some(settings.noise_gate_db),
        );
        let screen_supported = settings.is_gemini_4_live();
        let context = ConnectionContext {
            settings,
            key,
            history,
            audio: audio.clone(),
            events,
        };
        thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(_) => {
                    let _ = context
                        .events
                        .send(Event::Error("Could not start the audio engine.".into()));
                    return;
                }
            };
            runtime.block_on(run(context, receiver));
        });
        Self {
            commands,
            audio,
            screen_supported,
        }
    }
    pub fn mute(&self, value: bool) {
        if value {
            self.talk(false);
        }
        self.audio.muted.store(value, Ordering::Relaxed);
        let _ = self.commands.send(Command::Mute(value));
    }
    pub fn talk(&self, value: bool) {
        self.audio.talking.store(value, Ordering::Relaxed);
        let _ = self.commands.send(Command::Talk(value));
    }
    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }

    pub fn send_screen(
        &self,
        jpeg: Vec<u8>,
        note: Option<String>,
        active: Arc<AtomicBool>,
    ) -> Option<std_mpsc::Receiver<bool>> {
        if !self.screen_supported {
            return None;
        }
        let (result, receiver) = std_mpsc::channel();
        self.commands
            .send(Command::Screen(ScreenInput {
                jpeg,
                note,
                active,
                result,
            }))
            .ok()?;
        Some(receiver)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ConnectionContext {
    settings: Settings,
    key: String,
    history: Vec<MemoryMessage>,
    audio: AudioControls,
    events: Sender<Event>,
}

async fn run(context: ConnectionContext, mut commands: mpsc::UnboundedReceiver<Command>) {
    let (audio_tx, audio_rx) = mpsc::channel(32);
    let _streams = match AudioStreams::start(context.audio.clone(), audio_tx) {
        Ok(streams) => streams,
        Err(error) => {
            let _ = context.events.send(Event::Error(error));
            return;
        }
    };
    run_connection(&context, &mut commands, audio_rx).await;
    let _ = context.events.send(Event::Stopped);
}

mod connection;
mod turns;

#[cfg(test)]
mod tests;
