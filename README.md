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

**注意：** RMK のバージョンか、ビルドに使う機能の組み合わせが変わると、キーボードに保存した設定
（Vial で変えたキーマップなど）は消えて、初期値に戻ります。リリースノートに書くので確認してください。

## 設定を変える

### Vial で変えられるもの

キーマップ、コンボ、マクロなど。Vial を開くとキーボードが自動で認識されます。
ロックの解除は、左上と右上のキーを同時に押します。

### Vial で変えられないもの

ソースを変えてビルドし直します。よく変えそうな場所は次のとおりです。

| 変えたいもの | 場所 |
|---|---|
| 初期のキーマップ | `rmk-keyboard-agar-mini/src/keymap.rs` |
| タップとホールドの時間、コンボ、オートマウスレイヤ（待ち時間 1000 ms、レイヤ、残す修飾キー） | `rmk-keyboard-agar-mini/src/main.rs` の `configure_behavior` |
| 画面のデザイン | `ui-lab/slint/display.slint` |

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
