//! 窗口管理命令

use tauri::State;
use crate::app_context::AppContext;
use crate::window::models::{WindowPosition, window_check};
use crate::window::store;

/// 保存窗口位置和大小信息（向后兼容，默认保存到 main）
#[tauri::command]
pub fn save_window_position(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
    ctx: State<'_, AppContext>,
) -> Result<(), String> {
    let mut position = WindowPosition { x, y, width, height, maximized };
    window_check(&mut position);
    store::save_position(&ctx.launcher_config_path(), "main", &position)
}

/// 加载上次保存的窗口位置（向后兼容，默认加载 main）
#[tauri::command]
pub fn load_window_position(
    ctx: State<'_, AppContext>,
) -> Result<Option<WindowPosition>, String> {
    Ok(store::load_position(&ctx.launcher_config_path(), "main"))
}

/// 保存指定窗口的位置和大小
#[tauri::command]
pub fn save_window_position_by_label(
    label: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
    ctx: State<'_, AppContext>,
) -> Result<(), String> {
    let mut position = WindowPosition { x, y, width, height, maximized };
    window_check(&mut position);
    store::save_position(&ctx.launcher_config_path(), &label, &position)
}

/// 加载指定窗口的位置
#[tauri::command]
pub fn load_window_position_by_label(
    label: String,
    ctx: State<'_, AppContext>,
) -> Result<Option<WindowPosition>, String> {
    Ok(store::load_position(&ctx.launcher_config_path(), &label))
}

#[tauri::command]
pub fn start_window_drag(window: tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let ns_window = window.ns_window().map_err(|e| e.to_string())? as usize;

        if unsafe { macos_drag::pthread_main_np() } != 0 {
            return macos_drag::perform_drag(ns_window as *mut std::ffi::c_void);
        }

        let (tx, rx) = std::sync::mpsc::channel();
        window
            .run_on_main_thread(move || {
                let result =
                    macos_drag::perform_drag(ns_window as *mut std::ffi::c_void);
                let _ = tx.send(result);
            })
            .map_err(|e| e.to_string())?;

        rx.recv().map_err(|e| format!("窗口拖拽线程通信失败: {}", e))?
    }

    #[cfg(not(target_os = "macos"))]
    {
        window.start_dragging().map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "macos")]
mod macos_drag {
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct NSPoint {
        pub x: f64,
        pub y: f64,
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }

    unsafe extern "C" {
        pub fn pthread_main_np() -> i32;
    }

    type GetPointFn = unsafe extern "C" fn(Id, Sel) -> NSPoint;
    type GetIdFn = unsafe extern "C" fn(Id, Sel) -> Id;
    type GetIntFn = unsafe extern "C" fn(Id, Sel) -> i64;
    type GetF64Fn = unsafe extern "C" fn(Id, Sel) -> f64;
    type CreateEventFn = unsafe extern "C" fn(
        Id,
        Sel,
        u64,
        NSPoint,
        u64,
        f64,
        i64,
        Id,
        i64,
        i64,
        f32,
    ) -> Id;
    type VoidIdFn = unsafe extern "C" fn(Id, Sel, Id);

    fn selector(name: &[u8]) -> Sel {
        unsafe { sel_registerName(name.as_ptr() as *const c_char) }
    }

    fn class(name: &[u8]) -> Id {
        unsafe { objc_getClass(name.as_ptr() as *const c_char) }
    }

    pub fn build_drag_event(ns_window: Id) -> (Id, Result<(), String>) {
        unsafe {
            let msg: *const () = objc_msgSend as *const ();

            let get_id: GetIdFn = std::mem::transmute(msg);
            let get_int: GetIntFn = std::mem::transmute(msg);
            let get_f64: GetF64Fn = std::mem::transmute(msg);
            let get_point: GetPointFn = std::mem::transmute(msg);
            let create_event: CreateEventFn = std::mem::transmute(msg);

            let ns_window_number = get_int(ns_window, selector(b"windowNumber\0"));

            let nsevent_cls = class(b"NSEvent\0");
            let location = get_point(nsevent_cls, selector(b"mouseLocation\0"));

            let process_info_cls = class(b"NSProcessInfo\0");
            let process_info = get_id(process_info_cls, selector(b"processInfo\0"));
            let timestamp = if process_info.is_null() {
                0.0
            } else {
                get_f64(process_info, selector(b"systemUptime\0"))
            };

            let event = create_event(
                nsevent_cls,
                selector(
                    b"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:\0",
                ),
                1u64,
                location,
                0u64,
                timestamp,
                ns_window_number,
                std::ptr::null_mut(),
                0i64,
                1i64,
                1.0f32,
            );

            if event.is_null() {
                return (std::ptr::null_mut(), Err("构造原生鼠标拖拽事件失败".to_string()));
            }

            (event, Ok(()))
        }
    }

    pub fn perform_drag(ns_window: Id) -> Result<(), String> {
        if ns_window.is_null() {
            return Err("无效的 NSWindow 句柄".to_string());
        }

        let (event, status) = build_drag_event(ns_window);
        status?;

        unsafe {
            let msg: *const () = objc_msgSend as *const ();
            let send_void_id: VoidIdFn = std::mem::transmute(msg);
            send_void_id(
                ns_window,
                selector(b"performWindowDragWithEvent:\0"),
                event,
            );
        }

        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn synthesized_drag_event_is_left_mouse_down() {
            let (event, status) = build_drag_event(std::ptr::null_mut());
            assert!(status.is_ok(), "event synthesis failed: {:?}", status);
            assert!(!event.is_null());
            unsafe {
                let msg: *const () = objc_msgSend as *const ();
                let get_int: GetIntFn = std::mem::transmute(msg);
                let event_type = get_int(event, selector(b"type\0"));
                assert_eq!(event_type, 1);
                let click_count = get_int(event, selector(b"clickCount\0"));
                assert_eq!(click_count, 1);
            }
        }
    }
}
