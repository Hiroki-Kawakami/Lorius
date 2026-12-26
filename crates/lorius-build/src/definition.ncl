# Given the system built for and what Lorius says by language, evaluates the definition of an app:
# calls what in it is a function with what is there to use, and has Lorius say what the app does
# not have it say otherwise. `known` is what there is to say, in English, and `given` what the app
# does have it say.
fun target lorius definition =>
  let systems = ["macos", "windows"] in
  let args = {
    os = fun choices =>
      let unknown =
        std.record.fields choices
        |> std.array.filter (fun name => !(std.array.elem name systems))
      in
      if unknown != [] then
        std.fail_with "os knows macos and windows, not %{std.string.join ", " unknown}"
      else if std.record.has_field target choices then
        std.record.get target choices
      else
        null,
  }
  in
  let rec expand = fun value =>
    let value = if std.is_function value then value args else value in
    if std.is_record value then
      std.record.map (fun _ inner => expand inner) value
    else if std.is_array value then
      std.array.map expand value
    else
      value
  in
  let said = expand lorius in
  let own = fun strings =>
    if std.is_record strings then
      let own = std.record.get_or "lorius" {} strings in
      if std.is_record own then std.record.filter (fun _ text => text != null) own else own
    else
      {}
  in
  let as_default = fun strings =>
    std.record.to_array strings
    |> std.array.fold_left
      (fun all { field, value } => all & { "%{field}" | default = value })
      {}
  in
  let complete = fun language strings =>
    let own = own strings in
    if std.is_record strings && std.is_record own then
      let nearest = std.array.first (std.string.split "-" language) in
      let defaults = as_default (std.record.get_or nearest said.en said) in
      std.record.update "lorius" (defaults & own) strings
    else
      strings
  in
  let whole = expand definition in
  let strings = std.record.get_or "strings" {} whole in
  let by_language = std.is_record strings in
  {
    definition =
      if by_language && strings != {} then
        std.record.update "strings" (std.record.map complete strings) whole
      else
        whole,
    known = said.en,
    given = if by_language then std.record.map (fun _ strings => own strings) strings else {},
  }
