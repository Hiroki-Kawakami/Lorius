fun { os, .. } =>
{
  file = "ファイル",
  edit = "編集",
  view = "表示",
  window = os { macos = "ウインドウ", windows = "ウィンドウ" },
  help = "ヘルプ",
  services = "サービス",

  about = os { macos = "{app}について", windows = "{app} のバージョン情報" },
  settings = os { macos = "設定…", windows = "設定" },
  hide = "{app}を非表示",
  hide_others = "ほかを非表示",
  show_all = "すべてを表示",
  quit = "{app}を終了",
  exit = "終了",

  all_files = "すべてのファイル",

  new = os { macos = "新規", windows = "新規作成" },
  open = os { macos = "開く…", windows = "開く" },
  close = "閉じる",
  close_window = os { macos = "ウインドウを閉じる", windows = "ウィンドウを閉じる" },
  save = os { macos = "保存", windows = "上書き保存" },
  save_as = os { macos = "別名で保存…", windows = "名前を付けて保存" },
  print = os { macos = "プリント…", windows = "印刷" },

  undo = os { macos = "取り消す", windows = "元に戻す" },
  redo = os { macos = "やり直す", windows = "やり直し" },
  cut = os { macos = "カット", windows = "切り取り" },
  copy = "コピー",
  paste = os { macos = "ペースト", windows = "貼り付け" },
  select_all = os { macos = "すべてを選択", windows = "すべて選択" },
  find = os { macos = "検索…", windows = "検索" },

  enter_full_screen = "フルスクリーンにする",
  full_screen = os { macos = "フルスクリーン", windows = "全画面表示" },
  minimize = os { macos = "しまう", windows = "最小化" },
  zoom = os { macos = "拡大/縮小", windows = "最大化" },
  bring_all_to_front = "すべてを手前に移動",
  menu = "メニュー",
}
