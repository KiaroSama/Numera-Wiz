//! Save and independently reread a program stream through a selected browser file handle.
use super::super::{Deadline, fetch_json, js_error, source_segment};
use super::{
    abort_writer, call, create_writer, safe_document_name, selected_file_name, show_save_picker,
};
use js_sys::{Promise, Reflect, Uint8Array};
use nw_domain::{
    artifacts::ARTIFACT_CHUNK_BYTES,
    commands::{self, Request, Response},
    download::SaveControl,
    preview::{
        PROGRAM_PLAYBACK_MAX_SECONDS,
        program_delivery::{ProgramStreamIdentity, ProgramStreamVerifier, from_manifest},
    },
};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, ReadableStreamDefaultReader};

pub(in crate::web) fn select_program_destination() -> Result<Promise, String> {
    show_save_picker(
        "program-preview.mp4",
        "This browser lacks the File System Access save picker. Save the preview from desktop or CLI.",
    )
}

pub(in crate::web) async fn save_program(
    origin: &str,
    bearer: &str,
    capture: Request,
    picker: Promise,
    control: &SaveControl,
) -> Result<String, String> {
    let handle = JsFuture::from(picker).await.map_err(js_error)?;
    control.check().map_err(|error| error.to_string())?;
    let name = selected_file_name(&handle)?;
    if !safe_document_name(&name) {
        return Err("The browser did not return a safe file name".into());
    }
    let bytes = serde_json::to_vec(&capture).map_err(|error| error.to_string())?;
    let result = control
        .interruptible(fetch_json(origin, "/api/v1/commands", Some(bearer), bytes))
        .await
        .map_err(|error| error.to_string())??;
    let response: Response = commands::parse(result).map_err(|error| error.to_string())?;
    if response.request_id != capture.request_id || response.receipt_id.is_some() {
        return Err("Program response does not match the selected request".into());
    }
    if !response.ok {
        return Err(response.error.map_or_else(
            || "Owner returned no program manifest".into(),
            |error| error.to_string(),
        ));
    }
    let result = response
        .result
        .as_ref()
        .ok_or("Owner returned no program manifest")?;
    let input = from_manifest(&capture, result).map_err(|error| error.to_string())?;

    let window = web_sys::window().ok_or("Browser window unavailable")?;
    let controller = AbortController::new().map_err(js_error)?;
    let cancel = controller.clone();
    let callback = Closure::new(move || cancel.abort());
    let timer = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.as_ref().unchecked_ref(),
            ((PROGRAM_PLAYBACK_MAX_SECONDS + 65) * 1000) as i32,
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
    let (_, reader) = control
        .interruptible(source_segment::fetch_program_stream(
            &window, origin, bearer, &input, &signal,
        ))
        .await
        .map_err(|error| error.to_string())?
        .map_err(js_error)?;
    let writer = create_writer(&handle).await?;
    let expected = async {
        let expected = write_program(&reader, &writer, control).await?;
        deadline.complete();
        control.begin_commit().map_err(|error| error.to_string())?;
        JsFuture::from(call(&writer, "close", None)?)
            .await
            .map_err(js_error)?;
        Ok::<_, String>(expected)
    }
    .await;
    let expected = match expected {
        Ok(identity) => identity,
        Err(error) => {
            abort_writer(&writer).await?;
            return Err(error);
        }
    };
    verify_written_program(&handle, expected)
        .await
        .map_err(|error| {
            format!("The selected program file was saved, but could not be verified. {error}")
        })?;
    Ok(name)
}

async fn next_frame(reader: &ReadableStreamDefaultReader) -> Result<Option<Uint8Array>, String> {
    let frame = JsFuture::from(reader.read()).await.map_err(js_error)?;
    if Reflect::get(&frame, &JsValue::from_str("done"))
        .map_err(js_error)?
        .as_bool()
        == Some(true)
    {
        return Ok(None);
    }
    Reflect::get(&frame, &JsValue::from_str("value"))
        .map_err(js_error)?
        .dyn_into::<Uint8Array>()
        .map(Some)
        .map_err(js_error)
}

async fn write_program(
    reader: &ReadableStreamDefaultReader,
    writer: &JsValue,
    control: &SaveControl,
) -> Result<ProgramStreamIdentity, String> {
    let mut verifier = ProgramStreamVerifier::default();
    while let Some(frame) = control
        .interruptible(next_frame(reader))
        .await
        .map_err(|error| error.to_string())??
    {
        let mut offset = 0u32;
        while offset < frame.length() {
            control.check().map_err(|error| error.to_string())?;
            let end = frame
                .length()
                .min(offset.saturating_add(ARTIFACT_CHUNK_BYTES as u32));
            let chunk = frame.subarray(offset, end);
            verifier
                .push(&chunk.to_vec())
                .map_err(|error| error.to_string())?;
            JsFuture::from(call(writer, "write", Some(chunk.as_ref()))?)
                .await
                .map_err(js_error)?;
            control.set_copied(verifier.received());
            offset = end;
        }
    }
    verifier.finish().map_err(|error| error.to_string())
}

async fn verify_written_program(
    handle: &JsValue,
    expected: ProgramStreamIdentity,
) -> Result<(), String> {
    let file = JsFuture::from(call(handle, "getFile", None)?)
        .await
        .map_err(js_error)?
        .dyn_into::<web_sys::File>()
        .map_err(js_error)?;
    if file.size() != expected.bytes as f64 {
        return Err("The file length differs from the program stream".into());
    }
    let reader: ReadableStreamDefaultReader = file
        .stream()
        .get_reader()
        .dyn_into()
        .map_err(|error: js_sys::Object| js_error(error.into()))?;
    let mut verifier = ProgramStreamVerifier::default();
    while let Some(frame) = next_frame(&reader).await? {
        let mut offset = 0u32;
        while offset < frame.length() {
            let end = frame
                .length()
                .min(offset.saturating_add(ARTIFACT_CHUNK_BYTES as u32));
            verifier
                .push(&frame.subarray(offset, end).to_vec())
                .map_err(|error| error.to_string())?;
            offset = end;
        }
    }
    if verifier.finish().map_err(|error| error.to_string())? != expected {
        return Err("The file bytes differ from the program stream".into());
    }
    Ok(())
}
