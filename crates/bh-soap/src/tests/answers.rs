use bh_media::{Codec, PictureSize};

use crate::address::{Door, Lock, Place};
use crate::soap::{DEVICE, MEDIA1, MEDIA2, TT};
use crate::testing::parsed;
use crate::{device, media1, media2};

#[test]
fn a_clock_without_utc_is_none() {
    let read = |inside: &str| {
        let body = format!(
            "<d:GetSystemDateAndTimeResponse><d:SystemDateAndTime>{inside}\
             </d:SystemDateAndTime></d:GetSystemDateAndTimeResponse>"
        );
        parsed(DEVICE, "GetSystemDateAndTime", &body, device::read_clock)
    };
    assert_eq!(read("<t:LocalDateTime/>"), None);
    assert_eq!(read("<t:UTCDateTime><t:Time/></t:UTCDateTime>"), None);
}

#[test]
fn missing_fields_are_not_known() {
    let body = "<d:GetDeviceInformationResponse><d:Model> </d:Model><t:SerialNumber>1\
                </t:SerialNumber></d:GetDeviceInformationResponse>";
    let read = parsed(
        DEVICE,
        "GetDeviceInformation",
        body,
        device::read_information,
    );
    assert_eq!(read, device::Information::default());
}

#[test]
fn services_keep_the_port_we_know() {
    let services = device::Services {
        device: Some("http://192.0.2.1/onvif/device_service".to_owned()),
        media2: Some("http://192.0.2.1/m".to_owned()),
        events: Some("http://192.0.2.1:9000/e".to_owned()),
        media1: Some("nonsense".to_owned()),
        max_pull_points: None,
        others: Vec::new(),
    };
    let places = services.places(&Door {
        port: 8080,
        lock: Lock::Open("the test says so".to_owned()),
    });
    let place = |port, path: &str| {
        Some(Place {
            port,
            path: path.to_owned(),
        })
    };
    assert_eq!(places.media2, place(8080, "/m"));
    assert_eq!(places.events, place(9000, "/e"));
    assert_eq!(places.media1, None);
}

const ENCODER: &str = "token=\"e1\" GovLength=\"50\" Profile=\"High\"><t:Name>E</t:Name>\
    <t:UseCount>2</t:UseCount><t:Encoding>H265</t:Encoding><t:Resolution><t:Width>1920</t:Width>\
    <t:Height>1080</t:Height></t:Resolution><t:RateControl ConstantBitRate=\"false\">\
    <t:FrameRateLimit>25</t:FrameRateLimit><t:BitrateLimit>4000</t:BitrateLimit>\
    <t:DynamicGov>true</t:DynamicGov><t:MaxGovLength>300</t:MaxGovLength></t:RateControl>\
    <t:Multicast><t:Address><t:Type>IPv4</t:Type><t:IPv4Address>0.0.0.0</t:IPv4Address>\
    </t:Address><t:Port>0</t:Port><t:TTL>5</t:TTL><t:AutoStart>false</t:AutoStart></t:Multicast>\
    <t:Quality>70</t:Quality>";

#[test]
fn profiles_of_media2_are_read() {
    let body = format!(
        "<m:GetProfilesResponse><m:Profiles token=\"p1\" fixed=\"true\"><m:Name>One</m:Name>\
         <m:Configurations><m:VideoSource token=\"vc\"><t:SourceToken>v0</t:SourceToken>\
         </m:VideoSource><m:VideoEncoder {ENCODER}</m:VideoEncoder></m:Configurations>\
         </m:Profiles><m:Profiles token=\"p2\"/><m:Profiles/></m:GetProfilesResponse>"
    );
    let profiles = parsed(MEDIA2, "GetProfiles", &body, media2::read_profiles);
    assert_eq!(profiles.len(), 2);
    let source = profiles[0].source.as_ref().unwrap();
    assert_eq!(
        (source.configuration.as_str(), source.sensor.as_str()),
        ("vc", "v0")
    );
    let encoder = profiles[0].encoder.as_ref().unwrap();
    assert_eq!(encoder.codec, Some(Codec::H265));
    assert_eq!(encoder.size, PictureSize::new(1920, 1080).ok());
    assert_eq!((encoder.rate, encoder.gop), (Some(25.0), Some(50)));
    assert_eq!(encoder.key_frame_distance().unwrap().as_secs(), 12);
    assert_eq!(profiles[1].encoder, None);
}

/// What is sent to set an encoder reads back as the same encoder.
#[test]
fn an_encoder_goes_back_as_it_came() {
    let body = format!(
        "<m:GetVideoEncoderConfigurationsResponse><m:Configurations {ENCODER}</m:Configurations>\
         </m:GetVideoEncoderConfigurationsResponse>"
    );
    let name = "GetVideoEncoderConfigurations";
    let encoder = parsed(MEDIA2, name, &body, media2::read_encoders).remove(0);

    let sent = media2::set_encoder(&encoder).inside;
    let again = format!(
        "<q:{name}Response xmlns:q=\"{MEDIA2}\" xmlns:tt=\"{TT}\">{}</q:{name}Response>",
        sent.replace("q:Configuration", "q:Configurations")
    );
    let read = parsed(MEDIA2, name, &again, media2::read_encoders);
    assert_eq!(read, std::slice::from_ref(&encoder));

    let mut encoder = encoder;
    encoder.encoding = "H264".to_owned();
    encoder.codec = Some(Codec::H264);
    encoder.dynamic_gop = None;
    encoder.max_gop = None;
    encoder.rest.constant_bitrate = None;
    encoder.rest.session_timeout = Some("PT10S".to_owned());
    let name = "GetVideoEncoderConfiguration";
    let again = format!(
        "<q:{name}Response xmlns:q=\"{MEDIA1}\" xmlns:tt=\"{TT}\">{}</q:{name}Response>",
        media1::set_encoder(&encoder).inside
    );
    let read = parsed(MEDIA1, name, &again, media1::read_encoder);
    assert_eq!(read, [encoder]);
}

#[test]
fn options_of_both_versions_are_read() {
    let size = "<t:ResolutionsAvailable><t:Width>640</t:Width><t:Height>360</t:Height>\
                </t:ResolutionsAvailable>";
    let body = format!(
        "<m:GetVideoEncoderConfigurationOptionsResponse><m:Options GovLengthRange=\"1 300\" \
         FrameRatesSupported=\"30 12.5 x -1 NaN\" ProfilesSupported=\"Main High\" \
         DynamicGovSupported=\"1\"><t:Encoding>H264</t:Encoding>{size}\
         <t:ResolutionsAvailable><t:Width>0</t:Width></t:ResolutionsAvailable><t:BitrateRange>\
         <t:Min>1</t:Min><t:Max>9</t:Max></t:BitrateRange></m:Options>\
         </m:GetVideoEncoderConfigurationOptionsResponse>"
    );
    let name = "GetVideoEncoderConfigurationOptions";
    let options = parsed(MEDIA2, name, &body, media2::read_options).remove(0);
    assert_eq!(options.rates, [30.0, 12.5]);
    assert_eq!(options.gop, Some((1, 300)));
    assert_eq!(options.bitrate, Some((1, 9)));
    assert_eq!(options.sizes.len(), 1);
    assert_eq!(options.levels, ["Main", "High"]);
    assert!(options.dynamic_gop);

    let body = format!(
        "<o:GetVideoEncoderConfigurationOptionsResponse><o:Options><t:H264>{size}\
         <t:GovLengthRange><t:Min>1</t:Min><t:Max>50</t:Max></t:GovLengthRange><t:FrameRateRange>\
         <t:Min>0</t:Min><t:Max>2000000000</t:Max></t:FrameRateRange>\
         <t:H264ProfilesSupported>Main</t:H264ProfilesSupported></t:H264></o:Options>\
         </o:GetVideoEncoderConfigurationOptionsResponse>"
    );
    let options = parsed(MEDIA1, name, &body, media1::read_options).remove(0);
    assert_eq!(options.rates.len(), 240);
    assert_eq!(options.gop, Some((1, 50)));
}
