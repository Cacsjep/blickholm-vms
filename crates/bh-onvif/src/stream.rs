//! The media calls of a camera, whichever version of the service it speaks.

use bh_driver::{Fault, Transport};

use crate::address;
use crate::camera::Camera;
use crate::fault::Failure;
use crate::profile::{Encoder, Options, Profile};
use crate::read::{Reader, nothing};
use crate::soap::Question;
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

    /// The same question to whichever of the two services the camera is asked through.
    async fn either<T>(
        &self,
        (older, newer): (Question, Question),
        read_older: Reader<T>,
        read_newer: Reader<T>,
    ) -> Result<T, Failure> {
        if self.uses_media1() {
            self.ask(&older, read_older).await
        } else {
            self.ask(&newer, read_newer).await
        }
    }

    /// Asks for a key frame now, in every running stream of the profile.
    pub async fn key_frame(&self, profile: &str) -> Result<(), Failure> {
        let asked = (media1::key_frame(profile), media2::key_frame(profile));
        self.either(asked, nothing, nothing).await
    }

    /// The encoders that may go into a profile.
    pub(crate) async fn encoders(&self, profile: &str) -> Result<Vec<Encoder>, Failure> {
        let newer = media2::encoders(None, Some(profile));
        let asked = (media1::encoders(profile), newer);
        self.either(asked, media1::read_encoders, media2::read_encoders)
            .await
    }

    /// One encoder, as it is set now.
    pub async fn encoder(&self, token: &str) -> Result<Encoder, Failure> {
        let asked = (media1::encoder(token), media2::encoders(Some(token), None));
        let found = self.either(asked, media1::read_encoder, media2::read_encoders);
        let mut found = found.await?.into_iter();
        found.find(|encoder| encoder.token == token).ok_or_else(|| {
            Failure::new(Fault::AnswerNotUnderstood {
                asked: "GetVideoEncoderConfiguration".to_owned(),
                answer: "the encoder is not in it".to_owned(),
            })
        })
    }

    /// What an encoder can be set to, for each codec.
    pub async fn encoder_options(
        &self,
        encoder: &str,
        profile: &str,
    ) -> Result<Vec<Options>, Failure> {
        let newer = media2::options(encoder, profile);
        let asked = (media1::options(encoder, profile), newer);
        self.either(asked, media1::read_options, media2::read_options)
            .await
    }

    /// Every profile with this encoder changes with it. The camera may take other values: read
    /// it again.
    pub async fn set_encoder(&self, encoder: &Encoder) -> Result<(), Failure> {
        let asked = (media1::set_encoder(encoder), media2::set_encoder(encoder));
        self.either(asked, nothing, nothing).await
    }

    pub(crate) async fn add_encoder(&self, profile: &str, encoder: &str) -> Result<(), Failure> {
        let newer = media2::add_encoder(profile, encoder);
        let asked = (media1::add_encoder(profile, encoder), newer);
        self.either(asked, nothing, nothing).await
    }

    /// How many encoders the sensor runs at once. `None` when the camera does not say.
    pub(crate) async fn encoder_limit(&self, source: &str) -> Option<u32> {
        let asked = (media1::instances(source), media2::instances(source));
        let limit = self.either(asked, media1::read_instances, media2::read_instances);
        limit.await.ok().flatten()
    }

    /// The token of a new profile. In the older service it does not show the source yet.
    pub(crate) async fn create_profile(&self, name: &str, source: &str) -> Result<String, Failure> {
        let newer = media2::create_profile(name, source);
        let asked = (media1::create_profile(name), newer);
        self.either(asked, media1::read_created, media2::read_created)
            .await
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
        let asked = (
            media1::delete_profile(profile),
            media2::delete_profile(profile),
        );
        self.either(asked, nothing, nothing).await
    }
}
