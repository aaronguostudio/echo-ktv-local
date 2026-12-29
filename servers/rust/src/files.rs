//! Embedded browser bundle, local QR pairing, range requests and lazy artwork.
use super::Host;
use axum::{
    body::Body,
    http::{Request, header},
    response::{IntoResponse, Response},
};
use echo_ktv_rs::{Fault, MISSING, Result, jobs::lock, storage::regular};
use include_dir::{Dir, include_dir};
use qrcode::{Color, QrCode};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tower_http::services::ServeFile;

static WEB: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../clients/web");

fn qr(url: &str) -> Result<Vec<u8>> {
    let err = || Fault(500, "无法生成二维码");
    let code = QrCode::new(url).map_err(|_| err())?;
    let width = (code.width() + 6) * 8;
    let mut pixels = vec![255u8; width * width];
    for y in 0..code.width() {
        for x in 0..code.width() {
            if code[(x, y)] == Color::Dark {
                for row in (y + 3) * 8..(y + 4) * 8 {
                    let i = row * width + (x + 3) * 8;
                    pixels[i..i + 8].fill(0);
                }
            }
        }
    }
    let mut bytes = vec![];
    {
        let mut png = png::Encoder::new(&mut bytes, width as u32, width as u32);
        png.set_color(png::ColorType::Grayscale);
        png.set_depth(png::BitDepth::Eight);
        let mut writer = png.write_header().map_err(|_| err())?;
        writer.write_image_data(&pixels).map_err(|_| err())?;
    }
    Ok(bytes)
}
fn asset(name: &str) -> Result<Response> {
    let data = WEB.get_file(name).ok_or(MISSING)?.contents();
    let mime = mime_guess::from_path(name)
        .first_or_octet_stream()
        .to_string();
    let bytes = Body::from(data);
    Ok(([(header::CONTENT_TYPE, mime)], bytes).into_response())
}
async fn cover(host: &Host, id: &str, duration: f64) -> Result<Option<PathBuf>> {
    let dest = host.store.data.join("art").join(format!("{id}-cover2.jpg"));
    if regular(&dest) {
        return Ok(Some(dest));
    }
    let _permit = host.covers.acquire().await.map_err(|_| MISSING)?;
    if regular(&dest) {
        return Ok(Some(dest));
    }
    let src = host.store.media.join(id).join("original.mp4");
    if !regular(&src) || host.store.data.join("art").is_symlink() {
        return Ok(None);
    }
    let file = tempfile::Builder::new()
        .suffix(".jpg")
        .tempfile_in(host.store.data.join("art"))?;
    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "-nostdin",
            "-y",
            "-loglevel",
            "error",
            "-ss",
            &(duration * 0.34).min(55.).to_string(),
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(src)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=720:480:force_original_aspect_ratio=increase,crop=720:480",
            "-q:v",
            "3",
        ])
        .arg(file.path());
    if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(15), cmd.status()).await
        && status.success()
        && file.as_file().metadata()?.len() > 0
    {
        host.store.check()?;
        file.persist(&dest).map_err(|e| e.error)?;
        return Ok(Some(dest));
    }
    Ok(None)
}
pub async fn serve(host: &Host, req: Request<Body>, path: &str) -> Result<Response> {
    let (file, ttl) = match path {
        "/" => return asset("index.html"),
        "/tv" | "/tv/" => return asset("tv.html"),
        "/qr.png" => {
            return Ok((
                [(header::CONTENT_TYPE, "image/png")],
                qr(&format!("{}/", host.base))?,
            )
                .into_response());
        }
        _ if path.starts_with("/static/") => return asset(&path[8..]),
        _ if path.starts_with("/media/") => {
            let (id, variant) = path[7..].split_once('/').ok_or(MISSING)?;
            let mut r = lock(&host.room);
            r.check()?;
            if !r.tracks.contains_key(id) || !matches!(variant, "original" | "instrumental") {
                return Err(MISSING);
            }
            let dir = host.store.media.join(id);
            if dir.is_symlink() {
                return Err(MISSING);
            }
            (dir.join(format!("{variant}.mp4")), "public, max-age=3600")
        }
        _ if path.starts_with("/art/") => {
            let id = path[5..].strip_suffix(".jpg").ok_or(MISSING)?;
            let duration = {
                let mut r = lock(&host.room);
                r.check()?;
                let song = r.tracks.get(id).ok_or(MISSING)?;
                if song["embedded"] == true {
                    return asset("record.svg");
                }
                song["duration"].as_f64().unwrap_or_default()
            };
            let Some(dest) = cover(host, id, duration).await? else {
                return asset("record.svg");
            };
            (dest, "public, max-age=86400")
        }
        _ => return Err(MISSING),
    };
    if !regular(&file) {
        return Err(MISSING);
    }
    let mut response = ServeFile::new(file).try_call(req).await?.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, header::HeaderValue::from_static(ttl));
    Ok(response)
}
