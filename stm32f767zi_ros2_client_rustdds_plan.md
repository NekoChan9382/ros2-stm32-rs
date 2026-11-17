# STM32F767ZI 上で `ros2-client` + RustDDS を動作させる実装計画

## 1. 目的

NUCLEO-F767ZI（STM32F767ZI）上で、Rust 製の `ros2-client` と RustDDS
を利用し、PC 上の ROS 2 ノードと DDS/RTPS over UDP
で直接通信する組み込み ROS 2 ノードを実現できるか検証する。

最初から ROS 2 の全機能を実装するのではなく、まずは単一トピックの
Publish / Subscribe を成立させ、その後に
Discovery、QoS、安定性、リアルタイム性を段階的に評価する。

## 2. 前提と方針

### 対象ハードウェア

-   ボード：NUCLEO-F767ZI
-   MCU：STM32F767ZI、Arm Cortex-M7
-   クロック：最大 216 MHz
-   Flash：2 MB
-   SRAM：合計 512 KB（メモリ領域ごとの DMA
    アクセス可否・配置制約に注意）
-   Ethernet：オンチップ Ethernet MAC と DMA、ボード上の PHY / RJ45
    を利用
-   Rust ターゲット：`thumbv7em-none-eabihf`

F767ZI は Ethernet を備え、Rust から Ethernet を扱うための `stm32-eth`
と `smoltcp`
の組み合わせも候補になる。一方、メモリ容量が足りるかどうかよりも、RustDDS
が前提とする OS
ソケット・イベント処理をベアメタル環境へどう置き換えるかが主要なリスクになる。

### 目標アーキテクチャ

``` text
┌─────────────────────────────────────┐
│ STM32F767ZI                         │
│                                     │
│  Application                        │
│       │                             │
│  ros2-client                        │
│       │                             │
│  RustDDS (DDS / RTPS)               │
│       │  transport / event abstraction
│  Embedded UDP adapter               │
│       │                             │
│  smoltcp (IP / UDP / multicast)     │
│       │                             │
│  stm32-eth (Ethernet MAC + DMA)     │
└───────┬─────────────────────────────┘
        │ Ethernet / UDP / RTPS
        ▼
┌─────────────────────────────────────┐
│ Linux / PC                          │
│ ROS 2 (例：Jazzy + Cyclone DDS)      │
└─────────────────────────────────────┘
```

この図は目標形であり、現状の RustDDS に `smoltcp` の UDP
ソケットをそのまま渡せることを意味しない。RustDDS は現在 `mio` や OS の
UDP ソケット関連 API
を利用するため、実際にはネットワーク送受信とイベント通知を分離するリファクタリングが必要になる可能性が高い。

### 実装方針

1.  まず Ethernet ドライバと `smoltcp` だけで UDP 通信を確認する。
2.  `ros2-client` / RustDDS の依存関係と OS 依存箇所を監査する。
3.  最初の DDS 対応範囲は、固定メッセージ・単一トピック・最小限の QoS
    に絞る。
4.  初期段階では `no_std`
    化の完全性より、どの層に変更が必要かを明らかにする。
5.  変更量が大きすぎる場合は、RustDDS の全面移植に固執せず、組み込み向け
    DDS 実装や micro-ROS との比較を行う。

## 3. マイルストーン

### M0 --- ビルド環境と依存関係の監査

**目的：** `ros2-client` / RustDDS
のどの部分がベアメタルで障害になるかを具体化する。

**作業**

-   [x] Rust ターゲットを追加する（`thumbv7em-none-eabihf` は導入済み）。
-   [x] `ros2-client` の使用バージョンを `=0.11.1` に固定する。RustDDS は `ros2-client` 経由で `0.14.3` に lockfile 固定。
-   [x] 通常依存と feature を含む依存ツリーを取得する。
-   [x] `std`、OS
    ソケット、スレッド／イベントループ、時刻、乱数、UUID、ネットワークインターフェース列挙などの使用箇所を分類する。
-   [x] 実行時ライブラリと、ホスト上でのみ実行する `msggen` / CLI /
    サンプル用依存を分離できるか確認する。
-   [x] `thumbv7em-none-eabihf` 向け `cargo check` を実行し、初回障害を記録する（失敗）。

**調査コマンド**

``` bash
rustup target add thumbv7em-none-eabihf

cargo tree -e normal
cargo tree -e features
cargo tree -i mio
cargo tree -i mio-extras
cargo tree -i socket2
cargo tree -i netdev
cargo tree -i chrono
cargo tree -i clap

cargo check --target thumbv7em-none-eabihf
```

依存の分類は次のように記録する。

  ----------------------------------------------------------------------------------------------------
  分類                    意味                               対応例
  ----------------------- ---------------------------------- -----------------------------------------
  A                       `no_std` / `alloc` で利用可能      そのまま使う

  B                       feature や設定変更で利用可能       不要 feature を無効化する

  C                       OS                                 時刻、乱数、UDP、ネットワーク情報などの
                          依存部分を小さな抽象化へ置換可能   adapter を作る

  D                       実行モデルや API の変更が必要      `mio` 依存のイベント処理などを分離する
  ----------------------------------------------------------------------------------------------------

**完了条件**

-   依存ツリーと主要な `std` / OS 依存箇所が一覧化されている。
-   ターゲットビルドの最初の障害が、依存クレート・API・feature
    ごとに分類されている。
-   「小規模な移植で進められるか」「DDS
    コアの設計変更が必要か」を判断できる。

**調査結果（2026-10-23）**

-   環境：`rustc` に `thumbv7em-none-eabihf` は導入済み。依存解決は `ros2-client 0.11.1`、`rustdds 0.14.3`。
-   feature：`ros2-client` の default は `dds` + `jazzy`。`dds` を切ると DDS API 自体がなくなるため、この用途では無効化できない。`rustdds` に no_std 用 feature はない。
-   **A（no_std/alloc で利用可能）**：一部の純粋な codec / data structure 依存に限られる。現行 feature 展開全体には該当しない。
-   **B（feature で削減可能）**：`ros2-client` の `security` は default では無効。`rustdds/mio_08` も無効だが、default 経路は `mio 0.6` / `mio-extras` を使う。`clap` は `ros2-client` の通常依存で、`msggen` バイナリだけに閉じていない。`chrono` も `ros2-client` と RustDDS の通常依存。
-   **C（小さな adapter で置換可能）**：`netdev` によるインターフェース列挙、時刻取得、乱数・UUID 生成は候補。ただし現在の依存/API 境界は adapter 差し替え可能な形ではない。
-   **D（実行モデル/API 変更が必要）**：RustDDS は `mio 0.6`、`mio-extras`、`socket2` を通常依存し、UDP socket、mio polling/waker、イベントループに結合している。`ros2-client` の endpoint も `mio::Evented` を実装している。`std::thread` / `std::time::Instant` の利用も複数箇所にある。
-   クロスチェックの最初の障害は依存クレートの `std` 要求。`futures-core`、`futures-sink`、`futures-io`、`slab`、`memchr` などが `thumbv7em-none-eabihf` で `std` を見つけられず失敗し、`getrandom` も対象非対応で停止した。後続には `net2` / `mio` / `socket2` 等の OS socket 依存もあるため、feature を調整するだけでは解消しない。
-   `ros2-client` は `msggen` を bin として定義し、`clap` をライブラリの通常依存に持つ。現状の manifest では host-only tool と MCU runtime の依存分離はできていない。
-   **判断：** 小規模な移植では進めにくい。単一トピックに絞っても DDS discovery と transport が必要であり、少なくとも transport / polling / timer / interface 情報の抽象化が要る。現時点の証拠では、方針 B（DDS core と transport/executor の分離）が妥当。まず RustDDS に no_std/no-OS transport 境界を設けられる規模か、必要部分だけで最小試作して再評価する。

------------------------------------------------------------------------

### M1 --- STM32F767ZI の Ethernet と UDP を単独で成立させる

**目的：** DDS を導入する前に、ボード上の Ethernet
送受信経路を検証する。

**候補コンポーネント**

-   `stm32-eth`：STM32F7 Ethernet MAC / DMA ドライバ
-   `smoltcp`：Ethernet、ARP、IPv4、UDP、必要に応じて multicast
    を扱うネットワークスタック
-   `thumbv7em-none-eabihf`：ビルドターゲット

**作業**

-   [ ] `stm32-eth` の `stm32f767` feature と、必要な `smoltcp-phy`
    設定を確認する。
-   [ ] NUCLEO-F767ZI の RMII ピン、HSE 設定、PHY
    クロック条件を確認する。
-   [ ] Ethernet の初期化と割り込み処理を実装する。
-   [ ] 固定 IP で ARP と IPv4 通信を確認する。
-   [ ] PC との UDP unicast 送受信を確認する。
-   [ ] 必要に応じて UDP multicast の送受信を確認する。
-   [ ] パケットロス、送受信サイズ、CPU
    使用率、バッファ消費量を記録する。

**注意点**

-   Cortex-M7 の D-cache と Ethernet DMA の整合性を適切に管理する。
-   DMA descriptor / buffer の配置先が DMA
    からアクセス可能か、リンカスクリプトとメモリマップを確認する。
-   キャッシュの clean /
    invalidate、アラインメント、所有権移譲の扱いをドライバの仕様に従って検証する。
-   初期検証では DHCP や DNS などを避け、固定 IP
    によって問題箇所を限定する。

**完了条件**

-   ボードから PC へ UDP パケットを送信できる。
-   PC から送信した UDP パケットをボードで受信できる。
-   ARP / IP / UDP の動作を Wireshark などで確認できる。
-   Ethernet DMA とキャッシュに関する不安定な挙動がない。

------------------------------------------------------------------------

### M2 --- RustDDS の移植境界を設計する

**目的：** RustDDS の DDS/RTPS ロジックを極力維持しながら、OS
依存のネットワーク処理を置き換えられるか判断する。

**想定される障害箇所**

-   `mio` / `mio-extras` に依存したイベント通知・ポーリング
-   `socket2` や OS UDP ソケット API
-   インターフェース列挙やローカルアドレス検出
-   `std::time` / `chrono`、乱数、UUID、同期プリミティブなどの利用
-   `ros2-client` の非同期タスク実行モデルと、ベアメタル上の executor
    との接続

**作業**

-   [ ] DDS ロジック、UDP
    transport、イベント通知、時刻・乱数などの境界を特定する。
-   [ ] ネットワーク層の最小インターフェースを定義する。
-   [ ] `smoltcp` の socket を使う UDP adapter の責務を決める。
-   [ ] multicast、複数 UDP
    ポート、送信先アドレス、受信元インターフェースの扱いを整理する。
-   [ ] `ros2-client` が必要とする `async` / `spin()`
    相当の実行モデルを調査する。
-   [ ] ホスト側のコード生成ツールと、MCU
    に載せるランタイムコードを分離する。

**設計上の原則**

-   `smoltcp` socket を OS の UDP socket
    の代わりに直接渡せると仮定しない。
-   UDP の `send` / `receive`
    だけでなく、受信待ち、タイムアウト、周期的な処理、multicast group
    の管理を含めて抽象化する。
-   `std` 依存を機械的に削るのではなく、DDS
    の実行モデルをどこまで維持するかを先に決める。

**完了条件**

次のどちらで進めるか、根拠とともに決定する。

-   **方針 A：** 既存 API を維持しつつ OS 依存コンポーネントを置換する。
-   **方針 B：** DDS コアと transport / executor を分離するよう RustDDS
    をリファクタリングする。

大きな変更が必要なら、最小 Pub/Sub
を実装できる範囲だけを先に切り出し、全機能の移植は後回しにする。

------------------------------------------------------------------------

### M3 --- 最小 DDS Participant / Discovery を動かす

**目的：** STM32 上の実装が、PC 上の ROS 2 DDS participant
と発見プロトコルを交換できることを確認する。

**作業**

-   [ ] 固定 IP と ROS 2 側の `ROS_DOMAIN_ID` を設定する。
-   [ ] STM32 上で participant を生成する。
-   [ ] 必要な SPDP / SEDP の送受信と participant / endpoint discovery
    を確認する。
-   [ ] Wireshark で RTPS パケットを捕捉し、PC 側 ROS 2 の discovery
    と照合する。
-   [ ] discovery 周期、UDP ポート、multicast の設定を記録する。

**完了条件**

-   STM32 と PC の間で discovery が成立する。
-   PC 側で STM32 の participant / endpoint が観測できる、または STM32
    側で PC 側 endpoint を検出できる。
-   discovery が成立しない場合、IP / multicast / RTPS / endpoint
    設定のどこで止まっているか特定できる。

------------------------------------------------------------------------

### M4 --- 単一トピックの Publish / Subscribe

**目的：** ROS 2 と STM32 の双方向データ交換を最小構成で実証する。

**最初のメッセージ**

-   `std_msgs/msg/Int32` などの固定長で単純な型
-   初期段階では単一トピック、単一 publisher / subscriber に限定

**作業**

-   [ ] STM32 から ROS 2 の `/mcu_to_ros` へ周期 publish する。
-   [ ] ROS 2 側で受信値とタイムスタンプを記録する。
-   [ ] ROS 2 から `/ros_to_mcu` に publish する。
-   [ ] STM32 側で受信値を検証し、ログや GPIO などで受信を確認する。
-   [ ] ROS 2 側の QoS を明示し、まず Best Effort
    など最小構成から相互運用性を確認する。
-   [ ] メッセージ生成・シリアライズに必要なコードがホスト生成か MCU
    上生成かを整理する。

**完了条件**

-   STM32 → ROS 2 の値が継続的に届く。
-   ROS 2 → STM32 の値を STM32 が受信できる。
-   パケット損失、更新周期、データ型・シリアライズの問題を切り分けられる。

------------------------------------------------------------------------

### M5 --- メモリ、CPU、安定性の評価

**目的：** デモ動作に留まらず、組み込みノードとしての制約を定量化する。

**測定項目**

-   Flash 使用量
-   静的 RAM 使用量、ヒープ使用量（ヒープを使う場合）
-   UDP / RTPS の送受信バッファ使用量
-   CPU 使用率、処理周期
-   Publish / Subscribe 周期と遅延
-   パケットロス、再起動後の再発見、リンク断後の復帰
-   連続稼働時の安定性
-   DDS 処理が制御ループや割り込み処理を遅延させる程度

**作業**

-   [ ] `cargo build --release` のサイズを記録する。
-   [ ] リンカ map ファイルなどから RAM / Flash の使用状況を確認する。
-   [ ] 周期 publish の送信時刻と ROS 2
    側受信時刻を記録し、遅延分布を算出する。
-   [ ] 送信周期、メッセージサイズ、ネットワーク負荷を変えて測定する。
-   [ ] Ethernet 断、ROS 2 側再起動、相手 participant
    の再起動からの復帰を試す。
-   [ ] DDS
    処理をモーター制御などの周期タスクと共存させ、制御周期のジッタを測る。

**完了条件**

-   RAM / Flash の余裕が数値で示されている。
-   遅延の平均値だけでなく、最大値や分位点、損失率が記録されている。
-   再起動・リンク断・再発見時の挙動が把握できている。
-   制御処理と共存させる上での制約が明確になっている。

------------------------------------------------------------------------

### M6 --- QoS と実用性の拡張

**目的：** 最小 Pub/Sub
から、実際のロボット用途に必要な通信機能へ広げる。

**拡張候補**

-   [ ] Reliable QoS
-   [ ] History / depth 設定
-   [ ] 複数トピック
-   [ ] 複数 publisher / subscriber
-   [ ] 可変長・大きめのメッセージ
-   [ ] participant 再発見とエラー回復
-   [ ] 必要な ROS 2 message type の対応
-   [ ] 通信処理と制御ループの優先度・周期設計

**完了条件**

-   採用する QoS の組み合わせで ROS 2 と相互運用できる。
-   実アプリケーションのメッセージ量・更新頻度でメモリと遅延の要件を満たす。
-   満たせない機能や制約が文書化されている。

## 4. 優先順位と最初に着手する作業

推奨順は次の通り。

1.  **M0：依存関係監査** --- RustDDS / `ros2-client`
    の移植障害を把握する。
2.  **M1：Ethernet + UDP** --- DDS
    以前のハードウェア・ネットワーク経路を独立検証する。
3.  **M2：移植境界の設計** --- UDP transport
    とイベント処理をどこで置き換えるか決める。
4.  **M3：Discovery** --- ROS 2 との DDS/RTPS 相互運用性を確認する。
5.  **M4：双方向 Pub/Sub** --- 最小機能を完成させる。
6.  **M5：性能・安定性測定** --- 組み込み用途として評価する。
7.  **M6：QoS と機能拡張** --- 実用途に必要な機能だけ追加する。

特に、M0 と M1 を並行して進めるとよい。M0
でソフトウェア移植の規模を把握し、M1 で Ethernet
が安定して動くことを確かめることで、問題をハードウェア層と DDS
層に分離できる。

## 5. 主要リスクと対策

  ----------------------------------------------------------------------------------------------------------------
  リスク                     影響                               対策
  -------------------------- ---------------------------------- --------------------------------------------------
  `mio` / OS UDP socket      ベアメタルでビルド・実行できない   transport とイベント処理を分離する
  への依存                                                      

  `std` 依存が広範囲にある   `no_std` 化が大規模化する          依存クレート単位で分類し、ホスト用機能を分離する

  `ros2-client` の async     MCU の executor と統合しにくい     必要な async 機能を特定し、最小 executor / polling
  実行モデル                                                    方式を検討する

  DDS Discovery / multicast  PC から endpoint が見えない        Wireshark で SPDP / SEDP と multicast を確認する

  Ethernet DMA と D-cache    パケット破損や不定期な通信失敗     DMA バッファ配置、cache
                                                                maintenance、アラインメントを検証する

  SRAM 制約                  discovery や履歴バッファで RAM     topic 数、history
                             不足                               depth、受信バッファを段階的に増やす

  リアルタイム制御との競合   制御周期のジッタ増加               DDS を制御ループから分離し、周期と優先度を測定する

  移植コストが想定以上       研究・実装の範囲が膨らむ           最小 Pub/Sub に限定し、代替 DDS / micro-ROS
                                                                と比較する
  ----------------------------------------------------------------------------------------------------------------

## 6. 判断ゲート

以下の時点で継続方針を判断する。

### ゲート A：M0 完了後

-   [ ] 依存関係の大半が `no_std` 対応、または小さな adapter で置換可能
-   [ ] DDS コアの大幅な書き換えを避けられる見込みがある

満たさない場合は、RustDDS
の全面移植を前提にせず、必要機能を限定するか代替案を評価する。

### ゲート B：M1 完了後

-   [ ] UDP unicast が安定して動作する
-   [ ] 必要な multicast が扱える
-   [ ] DMA / cache 起因の不安定さが解消している

満たさない場合は DDS の統合に進まず、Ethernet 層を先に安定化する。

### ゲート C：M3 完了後

-   [ ] PC 側 ROS 2 participant と Discovery が成立する
-   [ ] RTPS パケットを解析して問題を追跡できる

ここで成立しない場合、単純なアプリケーション Pub/Sub
実装を増やすのではなく、transport、multicast、RTPS discovery
の問題を優先して解決する。

## 7. 参考資料

-   RustDDS repository: https://github.com/Atostek/RustDDS
-   RustDDS README / 実装状況:
    https://docs.rs/crate/rustdds/latest/source/README.md
-   RustDDS Cargo.toml:
    https://github.com/Atostek/RustDDS/blob/master/Cargo.toml
-   ros2-client repository: https://github.com/Atostek/ros2-client
-   ros2-client Cargo.toml:
    https://github.com/Atostek/ros2-client/blob/master/Cargo.toml
-   `stm32-eth` repository / STM32F7 と smoltcp の例:
    https://github.com/stm32-rs/stm32-eth
-   smoltcp documentation: https://docs.rs/smoltcp/latest/smoltcp/
-   STM32F767ZI product page:
    https://www.st.com/en/microcontrollers-microprocessors/stm32f767zi.html

## 8. 現時点の結論

NUCLEO-F767ZI は、Ethernet を利用した Rust 製 ROS 2
通信ノードの検証対象として妥当である。ただし、最大の不確実性は MCU
の演算性能より、RustDDS / `ros2-client` の OS 依存 API
と実行モデルをベアメタルへ適合させるコストにある。

したがって、**最初の到達目標は「F767ZI 上で UDP
を安定動作させ、移植境界を把握したうえで、単一トピックの双方向 Pub/Sub
が成立するか判断できる状態」**とする。完全な ROS 2
機能を最初から目指さず、各マイルストーンで継続可否を判断する。
