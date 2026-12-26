fun { os, .. } =>
{
  title = "Assets",
  greeting = "Hello, {name}",
  files = { by = "count", one = "{count} file", other = "{count} files" },
  words = { by = "count", one = "The poem has {count} word", other = "The poem has {count} words" },
  place = "This runs on " ++ os { macos = "macOS", windows = "Windows" },
  one_file = "Everything is in one file",
  language = {
    system = "As the system",
    english = "English",
    japanese = "日本語",
  },
  add = "Add",
  lorius.select_all = "Select Everything",
}
