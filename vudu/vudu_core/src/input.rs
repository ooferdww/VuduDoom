/// Platform-agnostic key codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Escape,
    Enter,
    Space,
    Tab,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    Shift,
    Ctrl,
    Alt,
    Char(char),
    Digit(u8),
    Function(u8),
    Unknown(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Platform-agnostic input event delivered from `vudu_os` to the game layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    KeyDown(KeyCode),
    KeyUp(KeyCode),
    MouseMove { dx: i32, dy: i32 },
    MouseButtonDown(MouseButton),
    MouseButtonUp(MouseButton),
    QuitRequested,
}