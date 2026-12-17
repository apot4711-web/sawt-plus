//! Windows per-user autostart: T1A stubs so the daemon compiles on Windows.
//! The real Windows autostart implementation (Task Scheduler / Run key and
//! startup folder) arrives in T1B.

pub const LAYER_SYSTEMD: &str = "systemd";
pub const LAYER_OPENRC: &str = "openrc";
pub const LAYER_DINIT: &str = "dinit";
pub const LAYER_XDG: &str = "xdg";
pub const LAYER_NONE: &str = "none";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerState {
    pub layer: &'static str,
    pub path: String,
    pub enabled: bool,
    pub up_to_date: bool,
    pub current: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub enabled: bool,
    pub layer: &'static str,
    pub detected: &'static str,
    pub reason: String,
    pub path: String,
    pub exec: String,
    pub up_to_date: bool,
    pub manual: String,
    pub layers: Vec<LayerState>,
}

impl State {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        let mut fields = vec![
            ("enabled".to_string(), J::Bool(self.enabled)),
            ("layer".to_string(), J::str(self.layer)),
            ("detected".to_string(), J::str(self.detected)),
        ];
        if !self.reason.is_empty() {
            fields.push(("reason".to_string(), J::str(&self.reason)));
        }
        fields.push(("path".to_string(), J::str(&self.path)));
        fields.push(("exec".to_string(), J::str(&self.exec)));
        fields.push(("up_to_date".to_string(), J::Bool(self.up_to_date)));
        if !self.manual.is_empty() {
            fields.push(("manual".to_string(), J::str(&self.manual)));
        }
        if !self.layers.is_empty() {
            fields.push((
                "layers".to_string(),
                J::Arr(self.layers.iter().map(LayerState::to_j).collect()),
            ));
        }
        J::Obj(fields)
    }

    pub fn to_json(&self) -> String {
        self.to_j().compact()
    }
}

impl LayerState {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        J::Obj(vec![
            ("layer".to_string(), J::str(self.layer)),
            ("path".to_string(), J::str(&self.path)),
            ("enabled".to_string(), J::Bool(self.enabled)),
            ("up_to_date".to_string(), J::Bool(self.up_to_date)),
            ("current".to_string(), J::Bool(self.current)),
        ])
    }
}

pub fn status() -> Result<State, String> {
    Ok(State {
        enabled: false,
        layer: LAYER_NONE,
        detected: LAYER_NONE,
        reason: "Windows autostart will be implemented in T1B".to_string(),
        path: String::new(),
        exec: String::new(),
        up_to_date: true,
        manual: String::new(),
        layers: Vec::new(),
    })
}

pub fn enable() -> Result<State, String> {
    Err("Windows autostart is not implemented yet".to_string())
}

pub fn disable() -> Result<(), String> {
    Err("Windows autostart is not implemented yet".to_string())
}
