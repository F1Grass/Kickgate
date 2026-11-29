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

1. Свали инсталатора `Kickgate_..._x64-setup.exe` от https://github.com/F1Grass/Kickgate/releases и го пусни.
2. Ако Windows покаже синия прозорец **"Windows protected your PC"**, натисни **More info**, после **Run anyway**.
   Това е защото инсталаторът още не е подписан (виж [CODE-SIGNING.md](CODE-SIGNING.md)), не защото има проблем.
3. При първото пускане Kickgate отваря **Set up Kickgate**: съветник, който показва всяко кликване, с бутони за копиране.
   Трябва ти **Spotify Premium** и 5 минути. Подробно (на английски, със снимки): [SETUP.md](SETUP.md). Раздел 4 по-долу е същото на български.

Раздели 2 и 3 са само за тези, които искат да променят кода.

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

## 4. Spotify приложение (съветникът го показва в приложението)

Spotify позволява до 5 потребители на едно developer приложение, затова всеки потребител на Kickgate си прави свое (безплатно е, но трябва Premium).
Съветникът **Set up Kickgate** се отваря сам при първото пускане. Отваря се и от **Home → Set up Spotify** или **Settings → Setup guide**.

1. Натисни **Open Spotify for Developers** и влез със своя Spotify Premium акаунт (ако пита, приеми условията).
2. На страницата **Create app** копирай с бутоните **Copy**:
   **App name:** `Kickgate`, **App description:** `My personal Kickgate player`,
   **Redirect URI:** точно `http://127.0.0.1:8898/login` (с `127.0.0.1`, не с `localhost`) и натисни **Add**.
3. При "Which API/SDKs are you planning to use?" отметни **Web API** и **Web Playback SDK** (задължително).
4. Приеми условията и натисни **Save**.
5. Отвори **Settings** на приложението и копирай **Client ID**. **Client secret** не го копирай и не го споделяй никога, не ни трябва.
6. Постави Client ID в съветника. Kickgate веднага пита Spotify дали е наред:
   - *Spotify doesn't know this Client ID*: копирай го пак (Client ID, не secret).
   - *The Redirect URI is missing*: в Settings на приложението натисни **Edit**, добави `http://127.0.0.1:8898/login` и **Save**.
7. Натисни **Log in with Spotify**, влез в браузъра, натисни **Agree** и се върни в Kickgate. Готово, следващия път входът става сам.

Ако акаунтът не е Premium, Kickgate го казва ясно ("Kickgate needs Spotify Premium").

## 5. Първата истинска песен (тест)

1. Пусни приложението (`cargo tauri dev` или инсталираното).
2. Мини през съветника (раздел 4). На Начало картата "Set up Spotify" изчезва, когато плейърът е готов.
3. Потърси песен горе в търсачката и я пусни. Панелът вдясно показва обложката и прогреса.

**Защо собствено Spotify приложение?** От ноември 2026 Spotify не дава ключа за звука на librespot за по-новите акаунти (librespot issue #1649). Затова Kickgate свири през официалния плейър на Spotify (Web Playback SDK) вътре в прозореца, а за него трябва твоето собствено Spotify приложение.

Ако нещо не стане, копирай червения текст от терминала и ми го прати.

## 6. Как работим заедно с Claude

- Казваш с думи какво искаш ("искам бутон за харесване на песен").
- Claude пише кода и тестовете и отваря pull request (предложение за промяна) в GitHub.
- Ти пускаш `cargo tauri dev`, пробваш и казваш дали ти харесва.
- Когато е добре, натискаш **Merge** в GitHub и промяната влиза в проекта.
