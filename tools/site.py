#!/usr/bin/env python3
"""Локальный сайт со всеми командами FlowKeep.

Запуск:  python3 tools/site.py          → собрать site/index.html и открыть http://127.0.0.1:8000
         python3 tools/site.py --build  → только собрать файл
Каталог ДК читается из src/access.rs. Полный перечень выявленных пробелов — docs/IRIS_MISSING_FEATURES.md.
"""
import html
import re
import sys
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
PORT = 8000

# status: "done" — реализовано, "plan" — в плане (из справочника Iris)
FEATURES = [
    {"title": "Меню и личка", "items": [
        ("/start", "Приветствие, панель кнопок, главное меню с баннером", "done"),
        ("/menu", "Главное меню с кнопками", "done"),
        ("/help", "Список команд с разделами (баннер и кнопки)", "done"),
        ("/profile", "Карточка профиля: имя, ID, план", "done"),
        ("/settings", "Ключ Gemini, режимы анализа и автоответчика", "done"),
        ("/set_key, /delete_key", "Ключ Gemini (шифруется AES-GCM)", "done"),
        ("/toggle_analysis, /toggle_autoreply", "Режимы анализа и автоответчика", "done"),
        ("/calc, /count, /time, /weather", "Калькулятор, обратный отсчёт, время, погода", "done"),
        ("/stats", "Личная статистика", "done"),
        ("/test_repeat", "Тест доставки сообщений (до 5 в личку)", "done"),
    ]},
    {"title": "Экономика", "items": [
        ("/balance, /daily", "Баланс и ежедневный бонус (с премиумом вдвое)", "done"),
        ("/pay", "Перевод Шоколадок (ответом)", "done"),
        ("/shop, /buy, /houses", "Дома за Шоколадки", "done"),
        ("/stars", "Пополнение Шоколадок за Telegram Stars", "done"),
        ("/premium", "Премиум: удвоенный бонус", "done"),
        ("/marry, /divorce, /spouse", "Свадьба (500 Шоколадок)", "done"),
        ("/currency", "Что такое Шоколадки", "done"),
    ]},
    {"title": "Игры и развлечения", "items": [
        ("/ttt", "Крестики-нолики на двоих (в группе — с кнопками, 2 минуты на ответ)", "done"),
        ("/checkers, /checkers_stop", "Шашки на двоих", "done"),
        ("/dice, /dice 50 4, /dice 50 чет", "Кубик со ставками (x5 на число, x2 на чет/нечет)", "done"),
        ("/coin, /coin 100 орёл", "Монетка со ставками (x2)", "done"),
        ("/8ball, /rate, /love", "Развлечения", "done"),
    ]},
    {"title": "Business (личные чаты владельца)", "items": [
        (".scam", "Проверка на скам", "done"),
        (".ai <запрос>", "Анализ переписки через Gemini", "done"),
        (".calc <выражение>", "Калькулятор в бизнес-чате", "done"),
    ]},
    {"title": "Группа: наказания и чистка", "items": [
        ("/mute, /unmute", "Мут: 10м, 2ч, 3д, 1н или навсегда (ответом или по id)", "done"),
        ("/ban, /unban", "Бан и разбан", "done"),
        ("/kick, /kicksilent (Кик тихо)", "Исключить; тихий вариант убирает команду без ответа", "done"),
        ("/warn", "Предупреждение; на 3-м — мут на сутки", "done"),
        ("!Снять варны N, !Снять все варны", "Уменьшить счётчик варнов или обнулить", "done"),
        ("!Варны лимит N, !Варны период", "Лимит и срок действия варнов (админы)", "done"),
        ("!Муты, !Проверить мут, !Мут период", "Список мутов, статус мута, мут по умолчанию", "done"),
        ("!Причина, !Модер теги +/-", "Причина наказания и отображение ID модератора", "done"),
        ("!Пург, !Пург тихо", "Удалить сообщения от отмеченного до команды (до 1000)", "done"),
        ("-Смс N, /delmsg N", "Удалить N последних сообщений (до 100, с Premium до 1000); ответом — одно", "done"),
        ("!Кик молчунов, !Кик неактив", "Кик неактивных участников (админы)", "done"),
        ("!Кик актив, !Кик новичков, !Кик по смс", "Кик по активности и числу сообщений (админы)", "done"),
        ("!Кто удалён, !Кик удалённых", "Журнал выходов и кик ранее исключённых (админы)", "done"),
    ]},
    {"title": "Группа: ранги модераторов (0–5)", "items": [
        ("+Модер [1–4]", "Назначить модератора с рангом (ответом или id)", "done"),
        ("!Повысить, !Понизить", "Изменить ранг на единицу", "done"),
        ("!Снять", "Снять ранг", "done"),
        ("!Модеры", "Список модераторов группы", "done"),
        ("+Завещание / Моё завещание / -Завещание", "Завещание роли создателя (создатель Telegram)", "done"),
        ("Вступить в наследство {ссылка}", "Наследник получает rank 5 от бота", "done"),
        ("Восстановить создателя", "Снять бото-создателя (создатель Telegram)", "done"),
        ("!Модер лог, !Кто назначил", "Журнал изменений рангов и источник назначения", "done"),
        ("!Снимаю полномочия", "Самоотставка модератора", "done"),
        ("Снять вышедших / !Снять всех", "Очистка рангов у вышедших или всех (админы Telegram)", "done"),
    ]},
    {"title": "Сетка чатов", "items": [
        ("Чаты", "Список известных боту чатов", "done"),
        ("+Глмодер / -Глмодер, +Гладмин / -Гладмин", "Глобальные роли сети (админы Telegram)", "done"),
        ("Сетка модеры, Сетка баны", "Списки глобальных ролей и банов", "done"),
        ("Сетка кик {ссылка}", "Кик из всех известных чатов (админы)", "done"),
    ]},
    {"title": "Утилиты и статистика", "items": [
        ("/timer, /timers, /timerdel", "Таймеры с уведомлением (личка и группы)", "done"),
        ("Когда зашёл {ссылка}", "Время вступления и последнего сообщения", "done"),
        ("Репорт / Репорты", "Репорт на участника и список для модераторов", "done"),
        ("Дежурный /dutyset /dutydel", "Дежурный модератор чата", "done"),
        ("День рождения: кнопки", "Дата выбирается кнопками (месяц → день), поздравление с анимацией", "done"),
        ("Топ: кнопки периода", "Переключение сегодня / 7 дней / 30 дней / всё кнопками", "done"),
    ]},
    {"title": "Награды и пользовательский RP", "items": [
        ("Наградить / Награды / Снять награды", "Награды участников (снятие — модераторы)", "done"),
        ("+рп название текст с %user% и %target%", "Пользовательская RP-команда (модераторы)", "done"),
        ("/rplist, /rpdel", "Список и удаление пользовательских RP-команд", "done"),
    ]},
    {"title": "Группа: антиспам и фильтры", "items": [
        ("/antispam", "Панель фильтров кнопками", "done"),
        ("/addword, /delword, /words", "Чёрный список слов", "done"),
        ("+Сайты домен, -Сайты домен", "Чёрный список запрещённых доменов (админы)", "done"),
        ("!Разрешить ссылку, !Удалить ссылку", "Белый список исключений из фильтра ссылок", "done"),
        ("+Чат ссылка по заявкам, -Чат ссылка, Чат-ссылка", "Приглашение по заявкам: создать, отозвать, показать", "done"),
        ("+Чаты / -Чаты", "Фильтр ссылок-приглашений в другие чаты (админы)", "done"),
        ("+Теги / -Теги", "Фильтр @упоминаний и #хэштегов (админы)", "done"),
        ("+Боты / -Боты", "Удалять сообщения других ботов (админы)", "done"),
    ]},
    {"title": "Группа: доступ команд (ДК) и исключения (ЛДК)", "items": [
        ("!дк, /acl", "Показать доступ ко всем командам", "done"),
        ("!дк погода 2", "Задать уровень: 0 — всем, 1–5 — от ранга, 6 — выключено", "done"),
        ("+дк погода / -дк погода", "Открыть всем / выключить", "done"),
        ("+Лдк погода (ответом)", "Исключение для участника", "done"),
        ("-Лдк погода (ответом)", "Снять исключение", "done"),
        ("!мдк", "Какие команды доступны мне", "done"),
        ("!Сброс команд, !Сброс дк N", "Вернуть по умолчанию", "done"),
    ]},
    {"title": "Группа: прочее", "items": [
        ("/setup", "Как настроить бота в группе", "done"),
        ("/help (в группе)", "Список команд группы", "done"),
        ("/menu, /balance, /dice и др. в группе", "Те же команды, что в личке, с учётом ДК", "done"),
        ("FlowKeep, погода Москва", "Текстовые команды с именем бота", "done"),
        ("!команда, .команда", "Префиксы «!» и «.» без имени бота", "done"),
    ]},
    {"title": "Недостающие функции из справочника Iris", "items": [
        ("Модерация: создатель и аудит", "Снять вышедших/всех, отставка, восстановление и передача создателя, завещание, наследство, кто админ/назначил, онлайн, лог и созыв модераторов", "plan"),
        ("Наказания: управление варнами", "Просмотр варнов, варнлист, снятие отдельных/всех варнов, лимит, период и чёрный список варнов", "plan"),
        ("Наказания: расширенные функции", "Список мутов, проверка мута, период мута, период бана, причина, банлист, амнистия, модер-теги и причина отдельной строкой", "plan"),
        ("ДК/ЛДК и триггеры", "Все ЛДК, импорт команд, сброс отдельного ДК, ДК в личке, лог ДК, переключатели РП/браков/команд и автореакции", "plan"),
        ("Чистка и активность", "Тихое удаление, Premium-лимит 1000, кик неактивных/активных/новичков/молчунов/удалённых и кик по числу сообщений", "plan"),
        ("Оформление и управление чатом", "Закрепы, название, топик, описание, правила, приветствие, ссылки и ссылки по заявкам, режимы чата/топика", "plan"),
        ("Telegram-администраторы и права", "Назначение ТГ-админов, должности, просмотр и изменение прав, теги администраторов", "plan"),
        ("Автоматическая защита чата", "Автокик и автокик молчунов, фильтры каналов/входов/выходов, минимальная регистрация, автозаявки, инвайты и антирейд", "plan"),
        ("Фильтры ссылок", "Отдельные фильтры чатов, сайтов, тегов, ссылок и ботов; белый и чёрный списки ссылок", "plan"),
        ("Служебные инструменты чата", "Проверка и обновление чата, код и ID чата, привязка, ID сообщения, переход к сообщению и управление ветками", "plan"),
        ("Сетка чатов", "Глобальные модераторы/администраторы, список чатов, глобальные баны и разбаны, сетевые кики, сетевой ДК и передача создателя", "plan"),
        ("Профиль и модераторская статистика", "Анкета, ID, топ всех участников, время входа, темы модераторов, голосования, репорты и дежурный", "plan"),
        ("Глобальные базы защиты", "Подключение и синхронизация глобальных баз антиспама и SCAM", "plan"),
        ("Органайзер и каталог", "Закладки, чатбук, заметки, таймеры, категории каталога и каталог модераторов", "plan"),
        ("Карта, инлайн и Business", "Карта, инлайн-команды (включая шёпот) и полноценный бизнес-бот для личных чатов", "plan"),
        ("Экономика Iris", "Ирис-голд, биржа, мешок, кубышка, ферма, чеки, розыгрыши и полноценные VIP/Premium-возможности", "plan"),
        ("Социальные модули", "Шипперинг, кланы, кружки, репутация и система наград", "plan"),
        ("Игры и речь", "Дуэли, кубы, рулетка, выбери, инфа, пинг, реакции и режим речи", "plan"),
        ("RP и пользовательские команды", "Более 40 RP-действий и пользовательские +рп-команды с %user% и %target%", "plan"),
    ]},
]

def read_catalog():
    """Каталог ДК из src/access.rs: (ключ, название)."""
    src = (ROOT / "src" / "access.rs").read_text(encoding="utf-8")
    block = re.search(r"CATALOG: &\[\(&str, &str\)\] = &\[(.*?)\];", src, re.S)
    if not block:
        return []
    return re.findall(r'\("([^"]+)",\s*"([^"]+)"\)', block.group(1))

def esc(s):
    return html.escape(s, quote=True)

def render(catalog):
    status_label = {"done": "готово", "plan": "в плане"}
    sections = []
    total = done = 0
    for sec in FEATURES:
        rows = []
        for cmd, desc, st in sec["items"]:
            total += 1
            done += st == "done"
            rows.append(
                f'<tr class="{st}"><td><code>{esc(cmd)}</code></td><td>{esc(desc)}</td>'
                f'<td><span class="tag {st}">{status_label[st]}</span></td></tr>'
            )
        sections.append(
            f'<section class="card"><h2>{esc(sec["title"])}</h2>'
            f'<table><tbody>{"".join(rows)}</tbody></table></section>'
        )
    acl_rows = "".join(
        f'<tr><td>{i}</td><td><code>{esc(key)}</code></td><td>{esc(label)}</td></tr>'
        for i, (key, label) in enumerate(catalog, 1)
    )
    acl = (
        '<section class="card" id="acl"><h2>ДК: какие команды можно настроить</h2>'
        '<p>Уровни: <b>0</b> — всем, <b>1–5</b> — от ранга, <b>6</b> — выключено. '
        'Изменить: <code>!дк погода 2</code> или <code>!дк 3 0</code> (номер подходит).</p>'
        '<table><thead><tr><th>№</th><th>Ключ</th><th>Название</th></tr></thead>'
        f'<tbody>{acl_rows}</tbody></table></section>'
    )
    return f"""<!doctype html>
<html lang="ru"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>FlowKeep — команды и документация</title>
<style>
:root {{ --bg:#f3f6fa; --card:#fff; --text:#1f2a36; --muted:#5b6b7b; --line:#e2e8f0; --ok:#1e8e4e; --plan:#8a6d1d; }}
@media (prefers-color-scheme: dark) {{
  :root {{ --bg:#15191f; --card:#1f252d; --text:#e8edf3; --muted:#9aa8b6; --line:#2d3641; --ok:#5fd38a; --plan:#e2c26b; }}
}}
* {{ box-sizing: border-box; }}
body {{ margin:0; font:15px/1.55 system-ui,-apple-system,"Segoe UI",sans-serif; background:var(--bg); color:var(--text); }}
header {{ padding:24px 20px 8px; max-width:960px; margin:auto; }}
h1 {{ margin:0 0 4px; font-size:24px; }}
.stats {{ color:var(--muted); }}
nav {{ max-width:960px; margin:12px auto 0; padding:0 20px; display:flex; flex-wrap:wrap; gap:8px; }}
nav a {{ color:var(--text); text-decoration:none; background:var(--card); border:1px solid var(--line); border-radius:999px; padding:4px 12px; font-size:13px; }}
main {{ max-width:960px; margin:16px auto 40px; padding:0 20px; display:grid; gap:14px; }}
@media(max-width:640px) {{ header {{padding:18px 14px 6px}} nav {{padding:0 14px}} main {{padding:0 10px}} .card {{padding:13px 11px; overflow-x:auto}} td,th {{padding:7px 5px; font-size:13px}} h1 {{font-size:22px}} }}
.card {{ background:var(--card); border:1px solid var(--line); border-radius:14px; padding:16px 18px; }}
.card h2 {{ margin:0 0 10px; font-size:17px; }}
input {{ width:100%; padding:10px 12px; border-radius:10px; border:1px solid var(--line); background:var(--card); color:var(--text); font-size:15px; margin:12px 0 4px; }}
table {{ width:100%; border-collapse:collapse; }}
td, th {{ text-align:left; padding:7px 6px; border-top:1px solid var(--line); vertical-align:top; }}
th {{ color:var(--muted); font-weight:600; border-top:none; }}
code {{ font:13px ui-monospace,Menlo,Consolas,monospace; background:rgba(127,140,155,.15); padding:1px 5px; border-radius:6px; word-break:break-word; }}
.tag {{ font-size:12px; padding:2px 8px; border-radius:999px; white-space:nowrap; }}
.tag.done {{ color:var(--ok); background:rgba(30,142,78,.12); }}
.tag.plan {{ color:var(--plan); background:rgba(138,109,29,.14); }}
tr.plan td:first-child {{ color:var(--muted); }}
.hidden {{ display:none; }}
</style></head>
<body>
<header>
<h1>FlowKeep</h1>
<div class="stats">Справочник команд, функций и настроек. Реализовано в проекте: {done} из {total} пунктов. Команд в каталоге ДК: {len(catalog)}.</div>
<input id="q" type="search" placeholder="Найти команду или функцию…" autofocus>
</header>
<nav>{''.join(f'<a href="#s{i}">{esc(s["title"])}</a>' for i, s in enumerate(FEATURES))}<a href="#acl">ДК</a></nav>
<main id="list">
{''.join(f'<div id="s{i}">{s_html}</div>' for i, s_html in enumerate(sections))}
{acl}
</main>
<script>
const q = document.getElementById('q');
q.addEventListener('input', () => {{
  const term = q.value.trim().toLowerCase();
  document.querySelectorAll('#list tbody tr, #acl tbody tr').forEach(tr => {{
    tr.classList.toggle('hidden', term !== '' && !tr.textContent.toLowerCase().includes(term));
  }});
  document.querySelectorAll('#list > div, #acl').forEach(box => {{
    const anyVisible = [...box.querySelectorAll('tbody tr')].some(tr => !tr.classList.contains('hidden'));
    box.classList.toggle('hidden', !anyVisible);
  }});
}});
</script>
</body></html>
"""

def build():
    catalog = read_catalog()
    SITE.mkdir(exist_ok=True)
    out = SITE / "index.html"
    out.write_text(render(catalog), encoding="utf-8")
    print(f"собрано: {out} (ДК: {len(catalog)} команд)")
    return out

def main():
    build()
    if "--build" in sys.argv:
        return
    handler = partial(SimpleHTTPRequestHandler, directory=str(SITE))
    host = "0.0.0.0" if "--public" in sys.argv else "127.0.0.1"
    port = PORT
    if "--port" in sys.argv:
        try:
            port = int(sys.argv[sys.argv.index("--port") + 1])
        except (ValueError, IndexError):
            raise SystemExit("Использование: python3 tools/site.py [--public] [--port 8000]")
    server = ThreadingHTTPServer((host, port), handler)
    shown_host = "0.0.0.0" if host == "0.0.0.0" else "127.0.0.1"
    print(f"сайт: http://{shown_host}:{port}  (остановка: Ctrl+C)")
    if host == "0.0.0.0":
        print("Сайт доступен другим устройствам в вашей Wi-Fi сети по локальному IP телефона/ПК.")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        server.server_close()

if __name__ == "__main__":
    main()
