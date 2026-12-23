# Our build of FFmpeg

`build.sh` builds the libraries that `bh-worker` loads (through `bh-decode`) and that both installers ship: FFmpeg 7.1, LGPL 2.1 or later, only the decoders H.264, H.265 and MJPEG, and scaling. No GPL parts, no outside library, no network, no file formats, no programs. Version, SHA-256 of the source archive and configure flags stand at the top of the script and nowhere else.

```sh
bash tools/ffmpeg/build.sh          # needs Linux, Docker and curl
```

| In `installer\out\ffmpeg\` | |
| --- | --- |
| `linux-x64\` | `libavutil.so.59`, `libswscale.so.8`, `libavcodec.so.61` |
| `windows-x64\` | `avutil-59.dll`, `swscale-8.dll`, `avcodec-61.dll` |
| in both of them | `COPYING.LGPLv2.1`, `LICENSE.md` (FFmpeg's), `SOURCE.txt` (version, sum, configure line, where the source is) |
| `source\` | the source archive, which is attached to every release |

An installer puts everything of `<system>-x64\` into the folder `ffmpeg` beside `bh-worker`. The licence wants the texts and `SOURCE.txt` to stay with the libraries, and the libraries to stay files that a person can replace.

- **Only what is known is needed.** The script stops when a library needs another one that is neither ours nor of the system. `libswresample` is not built, as these decoders do not need it. The DLLs hold the compiler's own library and need no DLL of MinGW.
- **Windows is cross-compiled** in the same container as Linux: one job, one compiler from Ubuntu's packages, no MSYS2, whose packages change every day.
- **In GitHub Actions** `.github\workflows\ffmpeg.yml` builds and caches it. `ci.yml` decodes a picture with the result on both systems.
- **A new version:** check the archive's signature (`.asc` beside it) with FFmpeg's release key, then change version and sum in the script. Read FFmpeg's security page now and then: these libraries read what cameras send.
- **Hardware decoding** comes later. It adds, for each codec, `--enable-hwaccel=...`: on Windows `--enable-d3d11va` with `h264_d3d11va2,hevc_d3d11va2`; on Linux `--enable-vaapi` with `h264_vaapi,hevc_vaapi`, which makes `libva` a library that is needed; for NVIDIA `--enable-ffnvcodec --enable-nvdec` with `h264_nvdec,hevc_nvdec`, which needs the headers of nv-codec-headers when building.
