# Kickgate: първи стъпки (на български)

Това ръководство е за човек без опит в програмирането. Прави стъпките една по една.

## 1. Какво има в проекта

- **Rust** е езикът, на който пишем логиката (филтъра за AI песни, DJ микса, алгоритъма).
- **Tauri** превръща нашия код в истинско Windows приложение (exe) с прозорец.
- `crates/kickgate-core/` е "мозъкът": логика без интерфейс, с тестове, които проверяват, че работи.
- `src-tauri/` е самото Windows приложение.
- `ui/` е как изглежда приложението (HTML, CSS, JavaScript).
- `blocklist/ai-artists.toml` е общият списък с AI изпълнители.

## Само искаш да го ползваш?

Свали инсталатора `Kickgate_..._x64-setup.exe` от https://github.com/F1Grass/Kickgate/releases , пусни го
и направи раздел 4 (Spotify приложение). Раздели 2 и 3 са само за тези, които искат да променят кода.

## 2. Инсталиране на инструментите (веднъж)

1. **Git**: свали от https://git-scm.com/download/win и инсталирай с настройките по подразбиране.
2. **Microsoft C++ Build Tools**: свали от https://visualstudio.microsoft.com/visual-cpp-build-tools/ ,
   при инсталирането избери "Desktop development with C++".
3. **Rust**: свали `rustup-init.exe` от https://rustup.rs и го пусни, натисни Enter за настройките по подразбиране.
4. Отвори нов прозорец **PowerShell** и напиши:
   ```
   cargo install tauri-cli --version "^2"
   ```
   Това отнема няколко минути.

## 3. Пускане на приложението

```
git clone https://github.com/F1Grass/Kickgate.git
cd Kickgate
cargo tauri dev
```

Първото пускане е бавно (5 до 10 минути), после е бързо. Трябва да се отвори прозорец "Kickgate".
Натисни бутона **Plan a demo DJ mix**, за да видиш DJ подреждането в действие.

Тестове: `cargo test -p kickgate-core`

## 4. Spotify приложение

Spotify позволява до 5 потребители на едно developer приложение, затова всеки потребител на Kickgate си прави свое (безплатно е, но трябва Premium).

1. Влез в https://developer.spotify.com/dashboard със своя Spotify Premium акаунт.
2. Натисни **Create app**.
3. **App name:** `Kickgate (личен)`, **Description:** `My Kickgate client`.
4. **Redirect URI:** точно `http://127.0.0.1:8898/login` (с `127.0.0.1`, не с `localhost`) и натисни **Add**.
5. При "Which API/SDKs are you planning to use?" отметни **Web API** и **Web Playback SDK** (задължително).
6. Приеми условията и натисни **Save**.
7. Отвори **Settings** и копирай **Client ID**. Това не е тайна парола, но **Client secret** не го споделяй никога и не ни трябва.
8. В Kickgate: **Settings → Spotify account**, постави Client ID в полето и натисни **Connect web player**. Влез в браузъра. Това се прави веднъж.

## 5. Първата истинска песен (тест)

1. Пусни приложението с `cargo tauri dev` (първия път се компилира librespot, отнема 5 до 15 минути).
2. На Начало, в полето **Test real Spotify playback**, натисни **Log in with Spotify**.
3. Отваря се браузърът със страницата за вход на Spotify. Влез с Premium акаунта си и разреши достъпа. Когато видиш "Kickgate is connected", затвори таба.
4. В Spotify (телефон или компютър) натисни **Share → Copy song link** на някоя песен.
5. Направи стъпка 8 от раздел 4 (Connect web player). В картата трябва да пише **Player: Spotify web player**.
6. Постави линка в полето и натисни **Play**. Песента трябва да засвири, а панелът вдясно показва обложката и прогреса.
7. Пауза, превъртане и звук работят от панела вдясно (или с интервал за пауза).

Следващия път входът става сам, без браузър. От **Settings → Account → Log out** можеш да излезеш.

**Защо два входа?** От ноември 2026 Spotify не дава ключа за звука на librespot за по-новите акаунти (librespot issue #1649). Затова Kickgate свири през официалния плейър на Spotify (Web Playback SDK) вътре в прозореца, а за него трябва твоето собствено Spotify приложение.

Ако нещо не стане, копирай червения текст от терминала и ми го прати.

## 6. Как работим заедно с Claude

- Казваш с думи какво искаш ("искам бутон за харесване на песен").
- Claude пише кода и тестовете и отваря pull request (предложение за промяна) в GitHub.
- Ти пускаш `cargo tauri dev`, пробваш и казваш дали ти харесва.
- Когато е добре, натискаш **Merge** в GitHub и промяната влиза в проекта.
