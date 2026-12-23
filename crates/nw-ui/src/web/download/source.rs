//! Save the exact retained source bytes to an empty, user-selected browser file.
use super::super::{Deadline, fetch_json, js_error, source_segment};
use super::{
    abort_writer, call, create_writer, readback_matches, safe_document_name, selected_file,
    selected_file_name, show_save_picker,
};
use js_sys::{Promise, Uint8Array};
use nw_domain::{
    commands::{self, Request, Response},
    download::SaveControl,
    preview::source_delivery,
};
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::AbortController;

pub(in crate::web) fn select_source_destination() -> Result<Promise, String> {
    show_save_picker(
        "source-preview.mp4",
        "This browser lacks the File System Access save picker. Save the preview from desktop or CLI.",
    )
}

async fn empty_file(handle: &JsValue, initial_modified: Option<f64>) -> Result<f64, String> {
    let file = selected_file(handle).await?;
    let modified = file.last_modified();
    if file.size() != 0.0 || initial_modified.is_some_and(|initial| modified != initial) {
        return Err("Choose an empty file for the source preview".into());
    }
    Ok(modified)
}

pub(in crate::web) async fn save_source(
    origin: &str,
    bearer: &str,
    capture: Request,
    source_sha256: &str,
    picker: Promise,
    control: &SaveControl,
) -> Result<String, String> {
    let handle = JsFuture::from(picker).await.map_err(js_error)?;
    control.check().map_err(|error| error.to_string())?;
    let name = selected_file_name(&handle)?;
    if !safe_document_name(&name) {
        return Err("The browser did not return a safe file name".into());
    }
    let modified = empty_file(&handle, None).await?;
    let body = serde_json::to_vec(&capture).map_err(|error| error.to_string())?;
    let response: Response = commands::parse(
        control
            .interruptible(fetch_json(origin, "/api/v1/commands", Some(bearer), body))
            .await
            .map_err(|error| error.to_string())??,
    )
    .map_err(|error| error.to_string())?;
    if response.request_id != capture.request_id || response.receipt_id.is_some() {
        return Err("Source preview response does not match the selected request".into());
    }
    if !response.ok {
        return Err(response.error.map_or_else(
            || "Owner returned no source preview manifest".into(),
            |error| error.to_string(),
        ));
    }
    let result = response
        .result
        .as_ref()
        .ok_or("Owner returned no source preview manifest")?;
    let manifest = source_delivery::manifest(&capture, result, Some(source_sha256))
        .map_err(|error| error.to_string())?;
    let window = web_sys::window().ok_or("Browser window unavailable")?;
    let controller = AbortController::new().map_err(js_error)?;
    let cancel = controller.clone();
    let callback = Closure::new(move || cancel.abort());
    let timer = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.as_ref().unchecked_ref(),
            30_000,
        )
        .map_err(js_error)?;
    let mut deadline = Deadline {
        window: window.clone(),
        timer,
        controller: controller.clone(),
        completed: false,
        _callback: callback,
    };
    let signal = controller.signal();
    let bytes = control
        .interruptible(source_segment::fetch_segment(
            &window, origin, bearer, &manifest, &signal,
        ))
        .await
        .map_err(|error| error.to_string())?
        .map_err(js_error)?;
    deadline.complete();
    empty_file(&handle, Some(modified)).await?;
    control.check().map_err(|error| error.to_string())?;
    let writer = create_writer(&handle).await?;
    let result = async {
        empty_file(&handle, Some(modified)).await?;
        control.check().map_err(|error| error.to_string())?;
        let data = Uint8Array::from(bytes.as_slice());
        JsFuture::from(call(&writer, "write", Some(data.as_ref()))?)
            .await
            .map_err(js_error)?;
        control.set_copied(bytes.len() as u64);
        empty_file(&handle, Some(modified)).await?;
        control.begin_commit().map_err(|error| error.to_string())?;
        JsFuture::from(call(&writer, "close", None)?)
            .await
            .map_err(js_error)?;
        Ok::<(), String>(())
    }
    .await;
    if let Err(error) = result {
        abort_writer(&writer).await?;
        return Err(error);
    }
    match readback_matches(&handle, &bytes).await {
        Ok(true) => Ok(name),
        Ok(false) => {
            Err("Saved preview differs from the verified bytes. Inspect the selected file.".into())
        }
        Err(error) => Err(format!(
            "The selected preview was saved, but could not be verified. {error}"
        )),
    }
}
