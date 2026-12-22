//! The media calls of a camera, whichever version of the service it speaks.

use bh_driver::{Fault, Transport};

use crate::address;
use crate::camera::Camera;
use crate::fault::Failure;
use crate::profile::{Encoder, Options, Profile};
use crate::read::nothing;
use crate::{media1, media2};

impl Camera {
    /// All stream profiles. Asked first after connecting: a camera whose newer media service
    /// fails here is asked through the older one from then on.
    pub async fn profiles(&self) -> Result<Vec<Profile>, Failure> {
        if !self.uses_media1() {
            match self.ask(&media2::profiles(), media2::read_profiles).await {
                Err(failure) if failure.is_answer() && self.fall_back_to_media1() => {
                    bh_log::info!(
                        "{}: Media2 failed ({failure}), Media is used instead",
                        self.host()
                    );
                }
                answer => return answer,
            }
        }
        self.ask(&media1::profiles(), media1::read_profiles).await
    }

    /// Where the stream of a profile is: an RTSP address with the host that was typed and
    /// without a login. Until this crate speaks HTTPS, the encrypted ways are refused here
    /// without asking the camera.
    pub async fn stream_address(
        &self,
        profile: &str,
        transport: Transport,
    ) -> Result<String, Failure> {
        if matches!(transport, Transport::Tls | Transport::Https) {
            return Err(Failure::new(Fault::StreamTransportRefused {
                asked: transport,
                offered: vec![Transport::Tcp, Transport::Udp],
            }));
        }
        let named = if self.uses_media1() {
            let question = media1::stream_address(profile, transport);
            self.ask(&question, media1::read_stream_address).await?
        } else {
            let question = media2::stream_address(profile, transport);
            self.ask(&question, media2::read_stream_address).await?
        };
        address::stream(&named, self.host()).ok_or_else(|| {
            Failure::new(Fault::AnswerNotUnderstood {
                asked: "GetStreamUri".to_owned(),
                answer: "it holds no RTSP address".to_owned(),
            })
        })
    }

    /// Asks for a key frame now, in every running stream of the profile.
    pub async fn key_frame(&self, profile: &str) -> Result<(), Failure> {
        let question = if self.uses_media1() {
            media1::key_frame(profile)
        } else {
            media2::key_frame(profile)
        };
        self.ask(&question, nothing).await
    }

    /// The encoders that may go into a profile.
    pub(crate) async fn encoders(&self, profile: &str) -> Result<Vec<Encoder>, Failure> {
        if self.uses_media1() {
            let question = media1::encoders(profile);
            self.ask(&question, media1::read_encoders).await
        } else {
            let question = media2::encoders(None, Some(profile));
            self.ask(&question, media2::read_encoders).await
        }
    }

    pub(crate) async fn encoder(&self, token: &str) -> Result<Encoder, Failure> {
        let found = if self.uses_media1() {
            self.ask(&media1::encoder(token), media1::read_encoder)
                .await?
        } else {
            let question = media2::encoders(Some(token), None);
            self.ask(&question, media2::read_encoders).await?
        };
        found
            .into_iter()
            .find(|encoder| encoder.token == token)
            .ok_or_else(|| {
                Failure::new(Fault::AnswerNotUnderstood {
                    asked: "GetVideoEncoderConfiguration".to_owned(),
                    answer: "the encoder is not in it".to_owned(),
                })
            })
    }

    pub(crate) async fn encoder_options(
        &self,
        encoder: &str,
        profile: &str,
    ) -> Result<Vec<Options>, Failure> {
        if self.uses_media1() {
            let question = media1::options(encoder, profile);
            self.ask(&question, media1::read_options).await
        } else {
            let question = media2::options(encoder, profile);
            self.ask(&question, media2::read_options).await
        }
    }

    pub(crate) async fn set_encoder(&self, encoder: &Encoder) -> Result<(), Failure> {
        let question = if self.uses_media1() {
            media1::set_encoder(encoder)
        } else {
            media2::set_encoder(encoder)
        };
        self.ask(&question, nothing).await
    }

    pub(crate) async fn add_encoder(&self, profile: &str, encoder: &str) -> Result<(), Failure> {
        let question = if self.uses_media1() {
            media1::add_encoder(profile, encoder)
        } else {
            media2::add_encoder(profile, encoder)
        };
        self.ask(&question, nothing).await
    }

    /// How many encoders the sensor runs at once. `None` when the camera does not say.
    pub(crate) async fn encoder_limit(&self, source: &str) -> Option<u32> {
        let asked = if self.uses_media1() {
            self.ask(&media1::instances(source), media1::read_instances)
                .await
        } else {
            self.ask(&media2::instances(source), media2::read_instances)
                .await
        };
        asked.ok().flatten()
    }

    /// The token of a new profile. In the older service it does not show the source yet.
    pub(crate) async fn create_profile(&self, name: &str, source: &str) -> Result<String, Failure> {
        if self.uses_media1() {
            let question = media1::create_profile(name);
            self.ask(&question, media1::read_created).await
        } else {
            let question = media2::create_profile(name, source);
            self.ask(&question, media2::read_created).await
        }
    }

    /// The step of the older service that the newer one does while creating.
    pub(crate) async fn add_source(&self, profile: &str, source: &str) -> Result<(), Failure> {
        if self.uses_media1() {
            let question = media1::add_source(profile, source);
            self.ask(&question, nothing).await?;
        }
        Ok(())
    }

    pub(crate) async fn delete_profile(&self, profile: &str) -> Result<(), Failure> {
        let question = if self.uses_media1() {
            media1::delete_profile(profile)
        } else {
            media2::delete_profile(profile)
        };
        self.ask(&question, nothing).await
    }
}
