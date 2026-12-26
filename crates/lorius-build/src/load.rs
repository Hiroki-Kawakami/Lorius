fn register(
    app: &mut lorius::App,
    family: &str,
    file: lorius::AssetFile,
) -> Result<(), String> {
    let data = file.read().map_err(|e| format!("the font {family}: {e}"))?;
    let name = app
        .register_font(&data)
        .map_err(|e| format!("the font {family}: {e}"))?;
    if name == family {
        Ok(())
    } else {
        Err(format!("the font {family} is {name}: set that as its `family`"))
    }
}
