Agar Mini / Neon Afterglow — Slint 480×480

Windowsでは ui-lab の Open-Agar-UI.cmd を起動する。Windowsの初期表示「Baked 22」は全周変形の事前生成版（22本・15 fps）。「Baked 11」は同じ位相・解像度・128コマの11本版。「3 ribbons / 8 fps」はSlintのPath 3本を125msごとに更新する。下段「11 lines」で採用済みのPath版、「Living ring」で部分変形を確認できる。下段の11/22 linesと15/20/30 fpsを独立に選べる。元の線番号0から21まで両端を含めて等間隔にサンプリングし、フレーム間隔に合わせて位相を進める。「Living ring」は部分更新方式の比較用。下段の「Arc sweep」「Curve sequence」で前回のA/Bとも比較できる。Layer ± は外部入力。Playと表示されている場合は押して再生に戻す。上段が本体の480×480、下段は外部イベントの模擬入力。

Living ringは22本の曲線に沿って変形の波が約3.5秒で一周する。リングを16区間に分け、変形中の隣接区間だけが画像の切り出し位置を変える。16枚の濃淡マスクを全配色で共有し、8px幅で着色する。33msタイマーの4回中3回をリング、1回を画面下のLED帯に割り当てる。描画負荷やパネル転送が遅い場合、実際の周期は長くなる。切替の420msは位相を保持して円周の光を優先し、その後同じ位置から続行。設定シート、Pause、消灯時は待機アニメーションを停止する。素材は python3 bake_flow.py で再生成できる。

Aは静止リングと、透明部分を切り詰めた12個の弧を使う。Bは同じ22本の曲線を6つの位相で描き出し、往復再生する。いずれも数字は245ms、リングは420ms。連打すると最新の入力で開始し直す。シートを開くとリングの演出は終了する。LED帯はホームの切替中だけ位相を保ち、終了後に動きを再開する。LEDの設定とカード編集は両案で共通。ドラッグするとリングがわずかに入力方向へ追従する。

表示する数字は0〜7。名前はRMKの初期キーマップに合わせた固定ラベル。中央数字のDejaVu Sans Boldはassetsに同梱。配布条件はassets/DejaVu-LICENSE.txtを参照。

ファームウェアは通常どおりdisplay.slintを読むと全周変形の11本・15 fpsになる。Bの連番はWindows比較画面とB専用の計測ビルドが参照する。元のPath版の曲線はafterglow.slintに残してある。素材の再生成はこのディレクトリで python3 bake_ribbon.py を実行する（Pillowが必要）。

計測はWSLで python3 compare_rings.py /tmp/agar-ring-test --flash を実行する。隣のagar-mini-ui-labから計測用の一時コピーを作り、同じレイヤー2→3のイベントを与える。33ms間隔で14フレームを採取し、A、Bそれぞれのmeasure.txt、RGB画像、横並びのcompare.webpを出力する。--flash を付けるとRMKのdisplay-ui-lab構成も別のtargetディレクトリでクロスビルドし、各size.txtにELFのセクションサイズを保存する。書き込みやドライバー操作は行わない。

2026-11-26の計測（PCのSlintソフトウェア描画、RGB565、2→3の14フレーム）
             描画平均 / 最大       転送対象の矩形 平均 / 最大       ファームウェア全体のフラッシュ量
A            0.469 / 0.893 ms       21.6% / 67%                   3.50 MiB
B            1.317 / 1.527 ms       76.2% / 87%                  10.10 MiB

面積はファームウェア側が返す単一の外接矩形。平均は各フレームの丸め済み面積から算出。時間はパネル転送を含まない。フラッシュ量はロードされるコード・定数・初期化データ等の合計で、デバッグ情報やBSSを除く。両案とも未書き込みで実機FPSは未計測。

全周変形のPC計測・比較画像は python3 compare_orbit.py /tmp/agar-orbit-comparison で再生成できる。組み込みの標準表示も全周変形の11本・15 fps。

Baked 11比較試作：480×360の実寸マスクを6倍で描いて縮小し、表示時は1:1で描画する。128コマ、15 fpsで約8.6秒周期。主変形は1周し、副変形は周期境界で形と速度がつながるよう近似した。生成は python3 bake_full_loop.py、RGB565計測と比較動画・試験ビルドは python3 compare_baked_orbit.py /tmp/full-loop --flash。実機速度は未測定。

Baked 22 の素材は python3 bake_full_loop.py --lines 22 で再生成。3案のRGB565計測・比較動画と個別の組み込みビルドは python3 compare_baked_orbit.py /tmp/agar-ribbon-trials --ribbons --flash。
