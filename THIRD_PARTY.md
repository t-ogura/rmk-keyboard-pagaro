# ライセンスと第三者の著作物

## このリポジトリ

このリポジトリのファームウェアは、配布するものとしては全体で
**GPL-3.0-only**（[LICENSE](LICENSE)）です。画面の描画に使っている Slint が、
マイコン上では GPLv3（または有償ライセンス）でしか使えないためです。

| フォルダ | ライセンス |
|---|---|
| `rmk-keyboard-agar-mini/`（ファームウェア本体） | GPL-3.0-only |
| `agar-mini-ui-lab/`、`agar-mini-ui/`（画面） | GPL-3.0-only |
| `ui-lab/slint/`（画面のデザイン） | GPL-3.0-only |
| `agar-mini-led/`（キー LED の色の計算） | MIT（単体でも使えるように。GPLv3 と両立します） |

Releases の UF2 ファイルのソースは、同じタグのこのリポジトリです。書き込み済みの
キーボードを人に渡すときは、このリポジトリの場所も一緒に伝えてください（GPLv3 の
求めるソースの提供）。ブートローダはロックしていないので、変更したファームウェアを
誰でも書き込めます。

## 組み込んでいるもの

| もの | ライセンス | 備考 |
|---|---|---|
| [RMK](https://github.com/rmk-rs/rmk)（[t-ogura/rmk](https://github.com/t-ogura/rmk) のフォーク） | MIT OR Apache-2.0 | PAW3222 トラックボールのドライバなどを足したフォーク |
| [embassy](https://github.com/embassy-rs/embassy)（embassy-rp ほか） | MIT OR Apache-2.0 | |
| [Slint](https://slint.dev) 1.19 | GPL-3.0-only を選択 | Slint は GPL-3.0-only / Royalty-free 2.0 / Software 3.0 の選択制。Royalty-free はマイコンには使えない |
| その他の Rust クレート | それぞれのライセンス（多くは MIT / Apache-2.0） | 一覧は `Cargo.lock`。`cargo tree` で確認できます |
| DejaVu Sans Bold（`ui-lab/slint/assets/DejaVuSans-Bold.ttf`） | Bitstream Vera Fonts のライセンス（DejaVu の変更分はパブリックドメイン） | 全文は `ui-lab/slint/assets/DejaVu-LICENSE.txt` |
| `ui-lab/slint/assets/` の `ribbon-*`、`glint-*`、`flow-mask-*`、`orbit-loop-*` の PNG | GPL-3.0-only（このリポジトリのもの） | `ui-lab/slint/` の `bake_ribbon.py`、`bake_flow.py`、`bake_full_loop.py` が生成したもの |
| `ui-lab/slint/assets/` の SVG アイコン（`ball`、`volume`、`spark`、`brand`） | GPL-3.0-only（このリポジトリのもの） | 数本の線だけの手書き SVG |
| `ui-lab/slint/assets/neon-halo.png`（ホーム画面の背景のぼんやりした光） | GPL-3.0-only（このリポジトリのもの） | このリポジトリの作者が自分で作った（生成した）画像 |

`ui-lab/slint/viewer/licenses/` は、Slint の画面プレビュー用プログラム（Windows 用、
このリポジトリには含めていません）に付いてくるライセンス文書です。

## 名前について

Pagaro は Agar Mini と互換のキーボードとして個人で作ったもので、Agar Mini の
作者とは関係ありません。フォルダ名やクレート名に残っている `agar-mini` は、
互換の対象を表すだけです。
