fun { os, .. } =>
{
  title = "アセット",
  greeting = "こんにちは、{name}さん",
  files = { by = "count", other = "{count}個のファイル" },
  words = { by = "count", other = "詩は{count}語" },
  place = os { macos = "macOS", windows = "Windows" } ++ "で動いています",
  one_file = "すべてが1つのファイルに入っています",
  language = {
    system = "システムに合わせる",
    english = "English",
    japanese = "日本語",
  },
  add = "追加",
  lorius.select_all = "全部選択",
}
