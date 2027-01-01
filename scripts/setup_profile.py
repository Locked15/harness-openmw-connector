"""Interactive profile setup. No secrets in command arguments or TOML."""
import getpass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import warnings

from set_key import save


def configure(name):
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", name):
        sys.exit("Имя профиля должно содержать латинские буквы, цифры, дефис или подчёркивание.")
    root = Path(__file__).resolve().parents[1]
    local = root / ".local"
    local.mkdir(mode=0o700, exist_ok=True)
    target = local / (name + ".toml")
    if target.exists() or local.is_symlink():
        sys.exit("Профиль уже существует или каталог является ссылкой.")
    origin = input("HTTPS-адрес LiteLLM без /v1 > ").strip()
    roles = {}
    for key, label in [
        ("chat", "Модель диалога"), ("target", "Модель выбора NPC"),
        ("summary", "Модель сводки"), ("stt", "Распознавание"),
        ("tts", "Модель синтеза (можно пропустить)"), ("voice", "ID голоса (можно пропустить)"), ("embed", "Поиск (можно пропустить)")
    ]:
        default = roles.get("chat") if key in ("target", "summary") else None
        value = input(label + (" [как для диалога]" if default else "") + " > ").strip() or default
        if value:
            roles[key] = value
    speech = False
    if "tts" in roles and "voice" in roles and roles["voice"] != "disabled":
        answer = input("Озвучивать ответы NPC? [да/нет, по умолчанию да] > ").strip().lower()
        if answer not in ("", "да", "нет", "yes", "no", "y", "n"):
            sys.exit("Укажите да или нет.")
        speech = answer in ("", "да", "yes", "y")
    roles.setdefault("tts", "disabled")
    roles.setdefault("voice", "disabled")
    lines = ['mode = "litellm"', '', '[gateway]', 'origin = ' + json.dumps(origin),
             f'key_file = "~/.config/project-harness/keys/{name}"', '', '[models]']
    lines.extend(f'{k} = {json.dumps(v, ensure_ascii=False)}' for k, v in roles.items())
    lines.append("speech_enabled = " + json.dumps(speech))
    home = Path.home()
    keys = home / ".config/project-harness/keys"
    if any(p.is_symlink() for p in (keys, keys.parent, keys.parent.parent)):
        sys.exit("В пути хранилища есть символическая ссылка.")
    with tempfile.NamedTemporaryFile(mode="w", dir=local, encoding="utf-8") as draft:
        draft.write("\n".join(lines)+"\n")
        draft.flush()
        checked = subprocess.run(["cargo", "run", "--features", "dev-cli", "--quiet", "--offline", "--locked", "--",
                                  "check-profile", draft.name], cwd=root, capture_output=True)
        if checked.returncode:
            sys.exit("Проверьте HTTPS-адрес и идентификаторы. Нужна локальная сборка cargo build --locked --features dev-cli.")
        if (keys / name).exists():
            sys.exit("Такое имя ключа занято. Укажите другое имя профиля.")
        save(keys, name, getpass.getpass("Ключ LiteLLM (скрытый ввод) > "))
        os.link(draft.name, target)
    print("Профиль сохранён в .local/" + name + ".toml. Запросов к шлюзу не было.")


if __name__ == "__main__":
    if os.name != "posix" or len(sys.argv) > 2 or not sys.stdin.isatty():
        sys.exit("Запустите в терминале macOS или Linux команду python3 scripts/setup_profile.py [name]")
    os.umask(0o077)
    warnings.simplefilter("error", getpass.GetPassWarning)
    try:
        configure(sys.argv[1] if len(sys.argv) == 2 else "home")
    except (OSError, EOFError, ValueError, getpass.GetPassWarning, KeyboardInterrupt):
        sys.exit("Настройка прервана. Проверьте права на каталоги и терминал.")
