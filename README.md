# Pagaro ファームウェア

Pagaro は、Agar Mini と互換の 40 キーのキーボードです（有線）。このリポジトリには、
そのファームウェアと 480×480 の AMOLED タッチ画面が入っています。

- マイコン：Pimoroni PGA2350（RP2350B）
- ファームウェア：[RMK](https://github.com/rmk-rs/rmk)（Rust）。キーマップは [Vial](https://get.vial.today/) で変更できます
- 画面：[Slint](https://slint.dev)（ソフトウェア描画）
- トラックボール：PAW3222

**状態：** 作者の実機で毎日使っています。ハードウェア（基板データ）はこのリポジトリには
ありません。`rmk-keyboard-agar-mini/hardware/` にあるのは、ファームウェアの確認に使う
ピン表だけです。

## 書き込むファイル

[Releases](../../releases) から、ケースの色に合わせて選びます。違うのは画面の初期の配色だけです。

| ファイル | 画面 |
|---|---|
| `pagaro.uf2` | 黒いケース向け（暗い画面） |
| `pagaro_pink.uf2` | 半透明ピンクのケース向け（淡いピンクの画面） |

## 書き込み方

1. キーボードを PC に **直接** USB でつなぎます（KVM やブリッジ経由では書き込めません）。
2. 書き込みモードに入れます。
   - **ファームウェアが動いているとき：** 右下のキーと右上のキーを押したまま、左上のキーを押します。
   - **初めて書くとき、または動かないとき：** MCU 基板の BOOT を押したまま RESET を押して離します。
3. PC に `RP2350` というドライブが出るので、UF2 ファイルをそこへコピーします。
   コピーが終わると、キーボードが自動で再起動します。

**注意：** キーボードに保存した設定（Vial で変えたキーマップ、画面で変えた LED やトラックボールの設定）は、
ふつうの更新では残ります。消えて初期値に戻るのは、保存データの形に関わるところ（RMK の保存の仕組みと、
保存するデータの型）か、ビルドに使う機能の組み合わせが変わったときだけで、そうなる版はリリースノートに
書きます。念のため、更新の前に Vial の「File → Save current layout」でキーマップを保存しておくと、
消えたときに「Load saved layout」で戻せます。

## 設定を変える

| 変えたいもの | どこで | 備考 |
|---|---|---|
| キーマップ（8 レイヤー） | Vial | ロックの解除は左上と右上のキーを同時に押します |
| エンコーダーの回転（レイヤーごと） | Vial | 押し込みはキーマップの最下段にあります |
| コンボ、マクロ、タップダンス | Vial | |
| トラックボール用のキー（Scroll hold、Scroll toggle、CPI −／＋、Precise hold、Auto mouse 入／切） | Vial の「User」タブ | 好きな位置に置けます。Scroll toggle、CPI、Auto mouse は画面の設定を切り替えるキーで、変えた値は画面に出て保存されます |
| タップとホールドの時間など（Tapping term、Permissive hold ほか） | Vial の「QMK Settings」 | すべてのタップとホールドのキー（最初からある 13 個を含む）に効きます。初期値はホールド 300 ms、Permissive hold |
| キー、サイド、トラックボールの LED（効果、色、明るさ、速さ） | 画面 | |
| トラックボールの速さ（CPI）、スクロール／ポインタの切り替え、上下の向き | 画面（Trackball の Ball） | |
| スクロールの速さ（5 段階）、横スクロール | 画面（Trackball の Scroll） | |
| オートマウスレイヤーの入／切、消えるまでの時間（0.5〜2 秒） | 画面（Trackball の Auto） | |
| 画面のテーマ（Agar Mini のケースの 12 色に合わせたもの：Black、Gray、Purple、Camo green、Red、Brass、Silver、White、Clear、Clear pink、Clear purple、Clear green） | 画面（Display の Theme） | テーマを足すときは `ui-lab/slint/display.slint` の `themes` と `theme-names` の最後に 1 つずつ、`theme-order` に並べたい位置で番号を書きます |
| スクロールのレイヤー（初めは 3、なしにもできる）とマウスのレイヤー（初めは 4） | 画面（Display の Layers） | 役割を移しても、レイヤーを呼ぶキーはそのままです（初めは D、K、Grave の長押しがレイヤー 3）。Vial で付け替えます |
| レイヤーの名前（一覧から選ぶ） | 画面（Display の Layers） | 名前を足すときは `ui-lab/slint/display.slint` の `layer-name-list` の最後に 1 つ書きます（画面に並ぶのは 16 まで） |
| レイヤーの数 | ビルド | `rmk-keyboard-agar-mini/src/keymap.rs` の `NUM_LAYER` |
| LED 設定（5）に使うレイヤー、スクロールとマウスのレイヤーの初めの値 | ビルド | `rmk-keyboard-agar-mini/src/keymap.rs` |
| オートマウスで残す修飾キー | ビルド | `rmk-keyboard-agar-mini/src/main.rs` の `configure_behavior` |
| センサーの向き、Precise hold の遅さ（1/4） | ビルド | `rmk-keyboard-agar-mini/src/main.rs`、`src/pointing_mode.rs` |
| 初期のキーマップ、タップとホールドの初期値、キーごとに別の判定にすること | ビルド | `rmk-keyboard-agar-mini/src/keymap.rs`、`src/main.rs` の `configure_behavior` |
| 画面のデザイン、選べるレイヤー名の一覧 | ビルド | `ui-lab/slint/display.slint` |

Vial はキーボードをつなぐと自動で認識します。ソースでキーごとに別の判定を決めた位置は、Vial で
そのキーを書き換えても、その判定が残ります。

「ビルド」の行を変えるには、ソースを書き換えてビルドし直します（次の節）。

## ビルドする

### GitHub でビルドする（PC に何も入れなくてよい）

1. このリポジトリを自分のアカウントに Fork します。
2. ファイルを変更してコミットします（GitHub のウェブ画面からでもかまいません）。
3. Fork の **Actions** タブでビルドが走ります。終わったら、その実行の **Artifacts** にある
   `firmware` に UF2 ファイルが入っています。

最初の一回だけ、Fork の Actions タブで実行の許可が必要なことがあります。

### 手元でビルドする（Linux / WSL）

```sh
# Rust（https://rustup.rs）を入れてから
cargo install flip-link cargo-binutils cargo-hex-to-uf2
cd rmk-keyboard-agar-mini
bash tools/uf2.sh usb-log,quiet-log,display-ui-lab-ribbon             # 黒いケース
bash tools/uf2.sh usb-log,quiet-log,display-ui-lab-ribbon,case-pink   # ピンクのケース
# → out/pagaro-*.uf2
```

Rust のバージョンと対象チップは `rust-toolchain.toml` で決まるので、rustup が自動で用意します。
ビルドの前に、`tools/check_pins.py` がピンの割り当てを `hardware/` のピン表と照らし合わせます。

機能（feature）の意味は `rmk-keyboard-agar-mini/Cargo.toml` に書いてあります。
`usb-log` を入れると、USB ケーブル越しにシリアルポートとしてログが出ます。`quiet-log` では
警告とエラーだけで、打ったキーは出ません。

## フォルダ

| フォルダ | 中身 |
|---|---|
| `rmk-keyboard-agar-mini/` | ファームウェア本体。立ち上げの記録は `docs/`（日本語） |
| `agar-mini-ui-lab/` | 画面をファームウェアに載せる部分と、PC で画面を動かすエミュレータ（`run-emulator.sh own`） |
| `ui-lab/slint/` | 画面のデザイン（`display.slint` とその部品、画像） |
| `agar-mini-led/` | 画面で選んだ効果での、キー LED の色の計算（`cargo test` で PC 上でテストできます） |
| `agar-mini-ui/` | 以前の小さなステータス画面（`display-ui`） |

## kb_bridge と一緒に使う

レイヤ 3 の上段の左から 4 つのキーは F21〜F24 です。kb_bridge（USB キーボードを Bluetooth で
複数の PC につなぐアダプタ）は、これを接続先 1〜4 の切り替えに使います。kb_bridge 経由でつないでいる間だけ、画面の右上に
「KB Bridge n」と、Bluetooth の状態を表す点が出ます。

| 点の色 | 状態 |
|---|---|
| 灰 | 未登録 |
| 黄 | 登録済み・接続待ち |
| 橙 | 接続したが入力がまだ届かない |
| 緑 | 入力できる |

## ライセンス

GPL-3.0-only です（[LICENSE](LICENSE)）。組み込んでいるものとそのライセンスは
[THIRD_PARTY.md](THIRD_PARTY.md) にまとめています。

USB の VID / PID はまだ仮の値です（作者の別のキーボードと同じ値）。
