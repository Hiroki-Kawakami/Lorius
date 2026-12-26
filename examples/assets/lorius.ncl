fun { os, .. } =>
{
  app = {
    name = "Lorius Assets",
    id = "com.example.lorius-assets",
    icon = "assets/app/icon.svg",
  },
  images = import "assets/images.ncl",
  icons = import "assets/icons.ncl",
  fonts.mono = "assets/fonts/JetBrainsMono-Variable.ttf",
  strings = {
    en = import "assets/strings/en.ncl",
    ja = import "assets/strings/ja.ncl",
  },
  bundle = {
    files.poem = "assets/data/poem.txt",
    libraries.linktest = os {
      macos = { dynamic = "vendor/linktest/liblinktest.dylib" },
      windows = {
        dynamic = "vendor/linktest/linktest.dll",
        "import" = "vendor/linktest/linktest.lib",
        static = "vendor/linktest/linktest-static.lib",
      },
    },
    single.features = ["one-file"],
  },
}
