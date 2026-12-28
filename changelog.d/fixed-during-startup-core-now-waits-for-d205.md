_2026-12-28_

## English

During startup Core now waits for its own KPM status read before checking for a conflicting module. A busy external manager still stops activation.

## Русский

При запуске Core теперь дожидается собственного чтения статуса KPM, прежде чем проверять конфликт модулей. Если канал занят другим процессом, активация по-прежнему блокируется.
