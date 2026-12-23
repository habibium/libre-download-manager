#[path = "../ldm-windows/resources.rs"]
mod resources;

fn main() {
    resources::embed("Libre Download Manager browser host");
}
