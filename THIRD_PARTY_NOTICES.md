# Sources and credits

Original Echo KTV code in this standalone distribution is provided under [MIT](LICENSE). Third-party materials retain their own terms. No permission to redistribute personal recordings or catalogs is implied.

- **Practice song.** The short bilingual exercise 灯火亮起来 is generated from the notes and words in `practice.py`. Its original skyline is in `static/city-lights.svg`. The package includes no recorded song, artist artwork, model weights or personal index.
- **Icons.** The bundled Lucide and Feather artwork retains the [ISC and MIT notices](static/LUCIDE-LICENSE.txt).
- **Optional English songs.** [RocketKaraoke](https://rocketkaraoke.com/songs/) credits its arrangements and recordings under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The host fetches a selected backing and timed lyrics from the provider. It transcodes the backing, makes a display video and estimates highlighting from line times. Keep the source, creator, license and change information with any permitted reuse. Attribution does not imply endorsement.
- **Tools.** The user supplies uv, Python and an FFmpeg build with ffprobe. Review the particular build and codecs before distributing binaries. Python dependencies are installed separately from [the hashed lock](requirements-core.lock). Playwright and its tooling are test dependencies from [the npm lock](package-lock.json). Their packages and browsers are not bundled.
- **Upstream context.** Work on the development edition involved [MaiBa KTV](https://github.com/xieweicong/maiba-ktv) and [PiKaraoke](https://github.com/vicwomg/pikaraoke). The preview omits those installations and the development edition’s external separation and transcription workers. See the [MaiBa GPL v3 notice](https://github.com/xieweicong/maiba-ktv/blob/19d90b4a6615811d6620872170aa97f8ed0b20c7/LICENSE) for the development dependency. This distribution does not include the MaiBa or PiKaraoke packages, the SoundTouch worklet, external video search or the recording downloader. The Echo license does not relicense upstream projects or third-party content.

## Dependency inventory

The macOS test environment installed Flask, Click, Werkzeug, Jinja2, MarkupSafe, ItsDangerous, Blinker, Waitress, NumPy, Pillow, qrcode, pypinyin and opencc-python-reimplemented. Refer to those installed distributions for their notices, including bundled native libraries. The lock also records platform-conditional dependencies. Test tooling uses Playwright, Playwright Core and optionally fsevents. The locks record exact versions and integrity data.

The preview invokes separately installed executables and does not ship an FFmpeg binary. Consult [FFmpeg’s build and license notes](https://www.ffmpeg.org/legal.html) for any future binary distribution. Keep the worklet and model audit separate if adding the development edition's audio processing.
