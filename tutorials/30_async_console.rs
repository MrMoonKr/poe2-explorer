use crate::editor::{Editor, Topic};
use eframe::egui;
use std::{io, sync::mpsc};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Editor::new(context, Topic::Console))
}

pub(crate) fn capture(context: egui::Context) -> mpsc::Receiver<String> {
    let (send, receive) = mpsc::channel();
    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(move || LogLine {
            send: send.clone(),
            context: context.clone(),
            bytes: Vec::new(),
        })
        .try_init();
    receive
}

struct LogLine {
    send: mpsc::Sender<String>,
    context: egui::Context,
    bytes: Vec<u8>,
}

impl io::Write for LogLine {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LogLine {
    fn drop(&mut self) {
        if !self.bytes.is_empty() {
            let text = String::from_utf8_lossy(&self.bytes).trim().to_owned();
            let _ = self.send.send(text);
            self.context.request_repaint();
        }
    }
}
