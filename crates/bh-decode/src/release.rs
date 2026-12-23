//! The versions of FFmpeg this crate knows, and what their files are called.

/// The major versions that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Release {
    pub avcodec: u32,
    pub avutil: u32,
    pub swscale: u32,
    /// Not used by us; libavcodec may need it.
    pub swresample: u32,
}

/// FFmpeg 7 and FFmpeg 6, in the order they are looked for.
pub(crate) const RELEASES: [Release; 2] = [
    Release {
        avcodec: 61,
        avutil: 59,
        swscale: 8,
        swresample: 5,
    },
    Release {
        avcodec: 60,
        avutil: 58,
        swscale: 7,
        swresample: 4,
    },
];

pub(crate) fn file_name(part: &str, major: u32) -> String {
    name_on(cfg!(windows), part, major)
}

fn name_on(windows: bool, part: &str, major: u32) -> String {
    if windows {
        format!("{part}-{major}.dll")
    } else {
        format!("lib{part}.so.{major}")
    }
}

/// Whether a file is a libavcodec of any version, on any system.
pub(crate) fn is_avcodec(file: &str) -> bool {
    file.starts_with("avcodec") || file.starts_with("libavcodec")
}

/// FFmpeg packs a version in one number: major, minor and micro.
pub(crate) fn major(version: u32) -> u32 {
    version >> 16
}

pub(crate) fn dotted(version: u32) -> String {
    format!(
        "{}.{}.{}",
        major(version),
        (version >> 8) & 0xff,
        version & 0xff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_each_version_have_their_names() {
        let names = |windows| {
            RELEASES.map(|release| {
                [
                    name_on(windows, "avcodec", release.avcodec),
                    name_on(windows, "avutil", release.avutil),
                    name_on(windows, "swscale", release.swscale),
                    name_on(windows, "swresample", release.swresample),
                ]
            })
        };
        assert_eq!(
            names(true),
            [
                [
                    "avcodec-61.dll",
                    "avutil-59.dll",
                    "swscale-8.dll",
                    "swresample-5.dll"
                ],
                [
                    "avcodec-60.dll",
                    "avutil-58.dll",
                    "swscale-7.dll",
                    "swresample-4.dll"
                ],
            ]
        );
        assert_eq!(
            names(false),
            [
                [
                    "libavcodec.so.61",
                    "libavutil.so.59",
                    "libswscale.so.8",
                    "libswresample.so.5"
                ],
                [
                    "libavcodec.so.60",
                    "libavutil.so.58",
                    "libswscale.so.7",
                    "libswresample.so.4"
                ],
            ]
        );
        for file in names(true).iter().chain(&names(false)) {
            assert!(is_avcodec(&file[0]) && !is_avcodec(&file[1]));
        }
    }

    #[test]
    fn a_version_is_read_from_its_number() {
        let version = (61 << 16) | (19 << 8) | 101;
        assert_eq!(major(version), 61);
        assert_eq!(dotted(version), "61.19.101");
        assert_eq!(dotted(u32::MAX), "65535.255.255");
    }
}
