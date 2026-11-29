# STM32F767ZI の DDS / ROS 2 通信

## 目的と前提

NUCLEO-F767ZI（STM32F767ZI、Cortex-M7）上で Rust の `no_std` ファームウェアを動かし、オンボード Ethernet の UDP 上で DDS/RTPS を実装する。PC 上の ROS 2 ノードと、micro-ROS Agent などの中継を介さずに通信する。最初の到達点は、単一トピックの Publish / Subscribe を両方向で確認すること。

ビルドターゲットは `thumbv7em-none-eabihf`。開発時は IPv4 の固定アドレス `10.0.0.1/24` を使う。`stm32f767zi_ros2_client_rustdds_plan.md` は RustDDS を検討していた時点の資料で、現在の採用方針はこのファイルに記す。

## 採用ライブラリ

| ライブラリ | 用途・状況 |
| --- | --- |
| `embassy-stm32` 0.6.0 | RCC、TIM4、RMII、PHY、Ethernet DMA の初期化と管理。導入済み。 |
| `embassy-executor` 0.10.0、`embassy-time` 0.5.1、`embassy-sync` 0.8.0 | タスク実行、時刻と待機、タスク間の受信キューや通知。導入済み。 |
| `embassy-net` 0.9.1 | 移行先。`Runner` と非同期 `UdpSocket` を使う。Ethernet、IPv4、UDP、マルチキャストの機能を有効にする。 |
| `smoltcp` 0.12、`embassy-net-driver` 0.2.0 | 現状は `SmoltcpDevice` を介して直接利用。Embassy Net への移行時に直接依存を整理する。`embassy-net` 0.9.1 は内部で smoltcp 0.13 系を使用する。 |
| `dust_dds` 0.16.0 | DDS/RTPS 本体。`default-features = false` で使用し、組み込み向け runtime と UDP transport を接続する。 |
| `embedded-alloc`、`heapless` | `LlffHeap` で DustDDS などの `alloc` を支え、固定容量の送信キューなどに `heapless` を使う。 |
| `defmt`、`defmt-rtt`、`panic-probe`、`probe-rs` | RTT ログ、パニック診断、実機への書き込み。 |

## 現在の実装

- `src/peripherals.rs` に Embassy の初期化と Ethernet ドライバをまとめている。現在は `SmoltcpDevice` で `smoltcp::phy::Device` に変換する。
- `src/udp_transport.rs` は `SocketSet` と DDS 用の3つのハンドルを管理する。`src/main.rs` の `network_task` は `UserUnicast` を対象に、1 ms の間隔で `poll` と UDP 送受信を進める。
- `src/dds.rs` に `MessageWriter`、`TxRequest`、`UdpParticipantFactory` がある。`dds_rx_task` は `DDS_RX` から取り出したデータを、登録済みの `TransportDataReceiver` があれば DustDDS に渡す。DDS runtime の接続とアプリ側の `create_participant(...).await` は未実装。
- Embassy Ethernet へ切り替えた時点で release ビルドは成功済み。切り替え後の実機 UDP 疎通と DDS 疎通は未確認。

## 実装方針と順序

1. **Embassy Net へ移行し、UDP エコーを通す。** Embassy STM32 の `Ethernet` を直接 `embassy_net::new` に渡し、専用タスクで `runner.run().await` を実行する。`7411/UDP` のエコーで実機のリンクと送受信を確認する。移行時に `SmoltcpDevice`、手動 `Interface::poll`、自前の `SocketSet` を置き換え、transport の宛先には `core::net::SocketAddr` などを使う。
2. **DDS 用の UDP 経路を用意する。** 初期構成は Domain ID 0、マイコン側 participant 1個。discovery multicast は `239.255.0.1:7400`、discovery unicast は `7410`、user unicast は `7411`。マルチキャスト用にポートを bind し、グループにも参加する。bind と広告する Locator のアドレス・ポートを一致させる。
3. **DustDDS の transport と runtime を接続する。** UDP RX は実際に受信した `[..len]` を所有するデータとして `DDS_RX` に渡す。`dds_rx_task` は `TransportDataReceiver::receive_message(...).await` を担当する。同期 API の `WriteMessage` は `TxRequest` をキューへ入れ、通知を受けた UDP タスクが送信元ソケットを選んで `send_to().await` する。共有データの借用やクリティカルセクションは `.await` をまたがせない。`DdsRuntime` の `Clock`、`Timer`、`Spawner` を Embassy につなぎ、ソケット準備後に `DomainParticipantFactoryAsync` を作って participant を生成する。
4. **DDS discovery から ROS 2 通信へ進む。** 同じドメインの PC と SPDP の送受信を確認し、次に SEDP で Writer / Reader のマッチを確認する。単一トピックの DDS データを両方向で通した後、ROS 2 側の RMW が使う DDS トピック名、型名、メッセージのシリアライズ、QoS を合わせ、ROS 2 の Publish / Subscribe で確認する。RTPS の確認には Wireshark、ファームウェアの状態確認には RTT ログを使う。

IPv4 Locator のエンコードは、16バイトアドレスの末尾4バイトに IPv4 アドレスを置く。現状の `ip_to_locator` は4バイトを配列全体にコピーしているため、participant を起動する前に修正する。`fragment_size = 1024` と現状の 512 バイトの送受信作業バッファも見直し、RTPS ヘッダ込みのデータグラムが収まるようにする。DMA リング、ソケットの RX/TX バッファ、DDS キュー、ヒープの RAM 使用量はそれぞれ見積もる。

## ビルドと実機起動

```sh
cargo build --release --target thumbv7em-none-eabihf
cargo run --release --target thumbv7em-none-eabihf
```

`cargo run` は `.cargo/config.toml` の runner を使い、`probe-rs run --chip STM32F767ZI` で書き込む。ビルド成功、UDP エコー、DDS discovery、ROS 2 トピック疎通は個別に確認結果を記録する。
