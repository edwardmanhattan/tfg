// Does the desktop's own chooser answer at all on this machine?
fn main() {
    let picked = rfd::FileDialog::new()
        .set_title("A chart for this console")
        .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
        .pick_file();
    println!("picked: {picked:?}");
}
