# Project Harness

Разговоры с NPC в мире Morrowind через OpenMW. Rust обрабатывает события, а Lua передаёт состояние игры и показывает субтитры. Сценарий запускается без игры, ключей и микрофона.

С установленным стабильным Rust выполните `cargo run --locked -- replay`. При первой сборке Cargo загрузит зависимости. В выводе ожидайте одну команду `SayMp3File` для `demo_merchant` и `pending=0`. Озвучка заменена тишиной. Процесс завершится сам.

[Документация Harness](docs/README.md) · [Разговор в игре](docs/operations/voice.md) · [Происхождение кода](docs/reference/origins.md) · [GNU GPL v3](LICENSE)

Основано на Zdo RPG AI Дмитрия Зганяйко. Изменения Project Harness от 31.12.2026 включают Rust-клиент, адаптацию Lua и документацию.
