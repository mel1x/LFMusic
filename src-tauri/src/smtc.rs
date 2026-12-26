//! Publish the desktop player to Windows system media controls.
use std::sync::mpsc;
use windows::{
    Foundation::TypedEventHandler,
    Media::{MediaPlaybackStatus as Status, MediaPlaybackType, SystemMediaTransportControls as Controls,
        SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs},
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::{Foundation::HWND, System::WinRT::{
        ISystemMediaTransportControlsInterop, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
    }},
    core::{HSTRING, Result, factory},
};

#[derive(serde::Deserialize, PartialEq)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

pub type Sender = mpsc::Sender<(Option<Track>, bool)>;

fn thumbnail(bytes: &[u8]) -> Result<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}

fn publish(controls: &Controls, track: &Track, cover: Option<Vec<u8>>) -> Result<()> {
    let display = controls.DisplayUpdater()?;
    display.ClearAll()?;
    display.SetType(MediaPlaybackType::Music)?;
    let props = display.MusicProperties()?;
    props.SetTitle(&HSTRING::from(&track.title))?;
    props.SetArtist(&HSTRING::from(&track.artist))?;
    props.SetAlbumTitle(&HSTRING::from(&track.album))?;
    if let Some(bytes) = cover && let Ok(art) = thumbnail(&bytes) {
        let _ = display.SetThumbnail(&art);
    }
    display.Update()
}

pub fn start(
    hwnd: isize,
    action: impl Fn(&'static str) + Send + Sync + 'static,
    cover: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static,
) -> Result<Sender> {
    let interop = factory::<Controls, ISystemMediaTransportControlsInterop>()?;
    // The main window owns the session for the lifetime of the player.
    let controls: Controls = unsafe { interop.GetForWindow(HWND(hwnd as _))? };
    controls.SetIsEnabled(false)?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsNextEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;
    let token = controls.ButtonPressed(&TypedEventHandler::<Controls, SystemMediaTransportControlsButtonPressedEventArgs>::new(
        move |_, args| {
            if let Some(args) = args.as_ref() {
                match args.Button()? {
                    Button::Play => action("play"),
                    Button::Pause => action("pause"),
                    Button::Next => action("next"),
                    Button::Previous => action("prev"),
                    _ => {}
                }
            }
            Ok(())
        },
    ))?;

    // Serialize changes and keep cover IO off the window thread.
    let (send, recv) = mpsc::channel::<(Option<Track>, bool)>();
    std::thread::Builder::new().name("windows-media".into()).spawn(move || {
        if let Err(error) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            eprintln!("Windows media thread: {error}");
            return;
        }
        let mut last = None;
        while let Ok(mut update) = recv.recv() {
            for newer in recv.try_iter() { update = newer; }
            let (track, playing) = update;
            if let Some(item) = track.as_ref() {
                if last.is_none() && !playing { continue }
                if track != last {
                    if let Err(error) = publish(&controls, item, cover(&item.path)) {
                        eprintln!("Windows media metadata: {error}");
                    }
                    let _ = controls.SetIsEnabled(true);
                }
                let _ = controls.SetPlaybackStatus(if playing { Status::Playing } else { Status::Paused });
            } else if last.is_some() {
                let _ = controls.SetPlaybackStatus(Status::Stopped);
                let _ = controls.SetIsEnabled(false);
                let _ = controls.DisplayUpdater().and_then(|d| d.ClearAll());
            }
            last = track;
        }
        let _ = controls.RemoveButtonPressed(token);
        let _ = controls.SetIsEnabled(false);
        drop(controls);
        unsafe { RoUninitialize() };
    })?;
    Ok(send)
}
