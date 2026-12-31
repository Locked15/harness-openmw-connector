# Harness OpenMW Connector

Коннектор связывает [ядро Harness](https://github.com/Locked15/project-harness/tree/develop) с Morrowind в OpenMW. Здесь находятся клиент Rust, игровые правила, скрипты Lua и патч движка для расширенного диалога. Для штатного OpenMW предусмотрен отдельный [текстовый канал OMWSE](https://github.com/Locked15/omwse/tree/develop).

## Быстрый старт

Для установки поверх OpenMW используй библиотеку из [Проверка OMWSE на штатном OpenMW](docs/operations/omwse.md).

Из корня коннектора со стабильным Rust выполни `cargo run --locked --features dev-cli -- replay`. При первой сборке Cargo загрузит зависимости, включая зафиксированную в `Cargo.lock` ревизию ядра. Клонировать ядро отдельно для этой команды не требуется.

Эмулятор воспроизведёт один ход без игры, ключей и микрофона. В выводе ожидай одну команду `SayMp3File` для `demo_merchant` и `pending=0`. Вместо озвучки используется тишина. Процесс завершится сам.

[Документация коннектора OpenMW](docs/README.md) · [Разговор в игре](docs/operations/voice.md) · [Происхождение кода](docs/reference/origins.md) · [GNU GPL v3](LICENSE)

Основано на Zdo RPG AI Дмитрия Зганяйко. Изменения Project Harness от 31.12.2026 включают Rust-клиент, адаптацию Lua и документацию.
