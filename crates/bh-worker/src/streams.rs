//! What the worker holds of a stream: its decoder, and the detector that compares its pictures.

use std::collections::BTreeMap;

use bh_media::StreamConfig;
use bh_model::error::ApiError;
use bh_motion::{Detector, Grey, Seen, Settings};

/// Decodes one stream. The tests play one, so they need no libraries.
pub trait Pictures {
    /// The next frame in the order of decoding, and the picture that is ready with it, if any.
    fn feed(&mut self, payload: &[u8], is_key: bool) -> Result<Option<Grey<'_>>, ApiError>;
}

/// Makes the decoder of a stream.
pub type Open<'a> = dyn Fn(&StreamConfig) -> Result<Box<dyn Pictures + 'a>, ApiError> + 'a;

pub type Streams<'a> = BTreeMap<u32, Stream<'a>>;

/// Frames in a row that could not be decoded, until it is said. A single one is the network's.
const FAILED: u32 = 5;

pub struct Stream<'a> {
    pub settings: Settings,
    detector: Detector,
    pictures: Option<Box<dyn Pictures + 'a>>,
    /// Why there is no decoder, until it was said.
    refused: Option<ApiError>,
    /// The next picture is compared. A decoder can give it some frames later.
    is_due: bool,
    waits_for_key: bool,
    failed: u32,
}

impl Default for Stream<'_> {
    /// The server says the settings before the first frame.
    fn default() -> Self {
        Self {
            settings: Settings {
                sensitivity: 50,
                threshold: 50,
            },
            detector: Detector::default(),
            pictures: None,
            refused: None,
            is_due: false,
            waits_for_key: true,
            failed: 0,
        }
    }
}

impl<'a> Stream<'a> {
    pub fn set_up(&mut self, opened: Result<Box<dyn Pictures + 'a>, ApiError>) {
        self.forget();
        self.failed = 0;
        match opened {
            Ok(pictures) => {
                self.pictures = Some(pictures);
                self.refused = None;
            }
            Err(why) => {
                self.pictures = None;
                self.refused = Some(why);
            }
        }
    }

    /// What comes next does not follow.
    pub fn forget(&mut self) {
        self.detector.forget();
        self.waits_for_key = true;
        self.is_due = false;
    }

    /// What is seen, when a picture was compared. An error is given once, and not again until a
    /// picture was decoded.
    pub fn feed(
        &mut self,
        payload: &[u8],
        is_key: bool,
        compare: bool,
    ) -> Result<Option<Seen>, ApiError> {
        let Some(pictures) = &mut self.pictures else {
            return self.refused.take().map_or(Ok(None), Err);
        };
        self.is_due |= compare;
        if self.waits_for_key && !is_key {
            return Ok(None);
        }
        self.waits_for_key = false;
        match pictures.feed(payload, is_key) {
            Ok(Some(grey)) => {
                self.failed = 0;
                let is_due = std::mem::take(&mut self.is_due);
                Ok(is_due.then(|| self.detector.feed(grey, self.settings)))
            }
            Ok(None) => Ok(None),
            Err(why) => {
                // What follows would show the damage as motion.
                self.waits_for_key = true;
                self.failed = self.failed.saturating_add(1);
                if self.failed == FAILED {
                    Err(why)
                } else {
                    Ok(None)
                }
            }
        }
    }
}
