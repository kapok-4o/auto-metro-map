# auto-metro-map 日本語ガイド

[English README](README.md) · [简体中文入门指南](README.zh-CN.md)

## ブラウザで試す

[ブラウザ版を開く](https://kapok-4o.github.io/auto-metro-map/)と、線網ファイルを
読み込んで地図を作れます。ファイルと計算結果はブラウザ内で処理され、外部へ
アップロードされません。操作の詳細は [web/README.md](web/README.md) にあります。

[ウィーン](docs/vienna.svg)、[ロンドン](docs/london.svg)、[成都](docs/chengdu.svg) の図は、
既定の描画設定と元の駅名で作成しました。長い路線の途中にも路線番号を表示し、
徒歩の乗り換えはできるだけ直線で結びます。

地図を移動するにはドラッグ、拡大縮小にはピンチまたはスクロールを使います。
地図を選んで `0` を押すと全体が表示されます。駅名またはホームをタップすると、
その駅に停車する路線を確認できます。

## GTFS から線網を作る

リポジトリのルートで、同梱の GTFS サンプルを読み込みます。

```sh
cargo run --offline --locked -p auto-metro-map-gtfs --example read_gtfs -- crates/gtfs/tests/feed
```

コマンドは JSON を標準出力に書きます。`network.json` に保存する場合は、末尾に
`> network.json` を付けてください。サンプルには `agency.txt`、`routes.txt`、
`trips.txt`、`stops.txt`、`stop_times.txt` が入っています。既定では metro、tram、
monorail を読み込み、bus は対象外です。

駅名の翻訳は任意の `translations.txt` から読み込めます。同梱例にはありません。

```sh
cargo run --offline --locked -p auto-metro-map-gtfs --example read_gtfs -- --translations crates/gtfs/tests/feed
```

`--date YYYYMMDD` はその運行日の便だけを対象にします。`--frequencies` は
`frequencies.txt` の出発間隔を便数に換算し、`--keep-branches` は未収録の区間を持つ
低頻度の経路も残します。`--transfers` は `transfers.txt` の双方向の徒歩リンクを読み込みます。
引数とエラーの形式は [read_gtfs.rs](crates/gtfs/examples/read_gtfs.rs) にあります。

Rust のコードから使う場合、GTFS の表をファイル名をキーにした
`BTreeMap<String, String>` に入れて `read` に渡します。必須の表は
`routes.txt`、`trips.txt`、`stops.txt`、`stop_times.txt` です。`agency.txt` があれば、
採用された路線の運営者名を地図の署名にします。翻訳や徒歩リンクを読むときは
`read_with` と `ReadOptions` を使います。定義は [crates/gtfs/src/lib.rs](crates/gtfs/src/lib.rs) にあります。

### 駅のまとめ方、翻訳、署名

`parent_station` を持つホームは親駅にまとめられます。親駅がないホームは、選択された
停車駅の中で同じ `stop_name` を持ち、150 メートル以内にある最初の駅と同じグループに
なります。駅のまとめ方を後から変える機能ではないので、元の GTFS では同じ駅に属する
ホームの関係を正しく記入してください。

`translations.txt` の `stops.stop_name` は `--translations` を付けたときに取り込まれます。
親駅の翻訳が優先され、同じ階層では `record_id` の行が `field_value` の完全一致より
優先されます。翻訳が要求された言語にない駅は、元の `name` に戻ります。翻訳は駅の
グループ分けや元の名前を変更しません。

`agency.txt` の運営者名は、採用された路線の `attribution` に入ります。運営者名がない
場合の署名は空で、ネットワーク名は `GTFS` になります。路線の運営者、モード、公開色、
全区間の組み合わせが同じ場合は、1 本の線としてまとめられます。

## JSON を描く

次の小さな線網は、日本語の駅名、同名駅、翻訳のフォールバック、環状線、データ提供者の
署名を一つの例にしています。`中央` は ID が異なる 2 駅です。2 つ目には `ja` の翻訳が
ないため、`--language ja` で元の `name` が使われます。`環状線` の経路は先頭の駅 ID を
末尾にも置いて閉じます。

```json
{
  "name": "小さな日本語線網",
  "names": {"ja": "小さな日本語線網", "en": "Small Japanese network"},
  "attribution": "サンプル交通局",
  "stations": [
    {"id": "central-east", "name": "中央", "names": {"ja": "中央", "en": "Central East"}, "lon": 139.70, "lat": 35.68},
    {"id": "central-west", "name": "中央", "names": {"en": "Central West"}, "lon": 139.69, "lat": 35.68},
    {"id": "harbour", "name": "港", "names": {"ja": "港", "en": "Harbour"}, "lon": 139.69, "lat": 35.67},
    {"id": "park", "name": "公園", "lon": 139.70, "lat": 35.67}
  ],
  "lines": [
    {"id": "loop", "name": "環状線", "short": "環", "color": "#d7263d", "paths": [["central-east", "central-west", "harbour", "park", "central-east"]]}
  ]
}
```

この JSON を `network.json` に保存して、同じルートから SVG を作ります。

```sh
cargo run --offline --locked -p auto-metro-map --example draw -- network.json map.svg --language ja --style schematic
```

上の例では `--language ja` が駅名と地図名に `names.ja` を使い、なければ `name` に戻ります。
英訳を原名に添えるには `--language ja` を `--bilingual en` に置き換えます。
ブラウザとコマンドラインの既定値は `schematic` です。普通駅を小さな円、乗換駅・終点・複数の路線が並んで停車する駅を大きな円で示します。
徒歩連絡は大きな円の中心を細い実線で結びます。`--stop-marker tick` で普通駅を短い線に変更できます。
`--style classic` で従来の表示、`--style transit` で乗換駅名を大きくした表示を選べます。
`--dark` で背景を暗くできます。大きな線網では外側の枝線を折り返して配置します。
`--no-fold-tails` で折り返しを無効にでき、`--fold-aspect 1.5` で目標の縦横比（幅÷高さ）を指定できます。

## ブラウザで用紙を選ぶ

**Map settings** の **Paper** で、縦長ポスター、スマートフォン、正方形、横長の用紙を
選べます。SVG と PNG は選んだ用紙に合わせた寸法で書き出されます。線網が指定の比率を
埋められない場合、設定欄には実際に近い比率が表示されます。`--aspect 0.72` を使うと、
コマンドラインでも縦長のページを指定できます。

## 路線を追加してやり直す

**Add a line** を選び、既存の駅を順にタップします。駅にない場所をタップすると新しい
停車駅を置けます。選択中は破線が表示され、worker が経路を計算します。実線のプレビューを
確認して **Confirm** を押すと路線が追加されます。既存の駅名の位置は変わりません。編集中の **Undo** は最後の停車駅を
戻し、追加後の **Undo** は最後に追加した路線を戻します。SVG と PNG には、確定した路線を
含む現在の表示全体が入ります。

## 制限と注意

- ページを再読み込みしたり別の線網に切り替えたりすると、追加した路線は消えます。保存が
  必要な場合は、元の JSON を編集して開き直してください。
- 1 駅に 8 本を超える異なる線路の接近がある場合、地図では名前を共有する連結円として
  描かれます。入力 JSON では駅を 1 つに保ちます。
- 地理座標のない新しい停車駅は、線図上の位置を保って扱われます。
- 既定の間隔で経路を作れない場合、worker は間隔を 50% にして再試行し、その値をスライダー
  に返します。
- GTFS の路線色が無効または未指定でも読み込みはできますが、線を見分けられる代替色が
  使われます。白は有効な色として照合されますが、白い用紙では見える代替色になります。
- 生成される線図は読み込んだ地理座標を整理した図です。ブラウザの切り替え表示では、元の
  地理位置と線図を補間できます。

コードのライセンスは [MIT ライセンス](LICENSE) です。`examples` の線網データには
OpenStreetMap contributors の [ODbL](https://www.openstreetmap.org/copyright) など、
別のデータライセンスが適用される場合があります。データごとの出典も確認してください。
