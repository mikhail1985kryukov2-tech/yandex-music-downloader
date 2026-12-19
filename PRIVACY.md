# Конфиденциальность / Privacy policy

Yandex music downloader работает на компьютере пользователя. В программе нет аналитики, рекламных модулей или отправки отчётов разработчику.

## Какие данные получает Яндекс

При входе по коду программа отправляет Яндексу имя приложения, случайный идентификатор устройства и параметры авторизации. Пароль и капчу пользователь вводит на сайте Яндекса. При входе по токену программа использует предоставленный пользователем токен.

Для работы с коллекцией приложение передаёт API Яндекс Музыки токен авторизации и запрашивает сведения об аккаунте, плейлистах и треках. При загрузке музыки программа обращается к серверам Яндекса за аудиофайлами и обложками. Сетевые сервисы видят IP-адрес и технические данные запросов. Применяется [политика конфиденциальности Яндекса](https://yandex.ru/legal/confidential/).

## Что остаётся на компьютере

Программа использует токен в памяти во время сеанса и не записывает его в настройки. При копировании кода входа он также попадает в системный буфер обмена. Открытые страницы Яндекса могут сохраняться в истории браузера.

В `%LOCALAPPDATA%\MusicSaver\settings.json` хранятся папка для загрузки, число одновременных загрузок и настройка звука. MP3 с метаданными и доступными обложками сохраняются в выбранной папке. Если папка синхронизируется с облаком, синхронизацией управляет соответствующая служба.

Для удаления приложения закройте его и удалите EXE. Чтобы сбросить настройки, удалите указанный файл `settings.json`. Музыка останется в выбранной папке. Доступ приложения к аккаунту можно отозвать в настройках Яндекс ID.

## English summary

The app does not send telemetry to its maintainer. Signing in and using the library contacts Yandex for authorization, account and playlist data, audio and artwork. Yandex receives request data including the IP address. See [Yandex’s privacy policy](https://yandex.ru/legal/confidential/). The app keeps the access token in memory during the session. It stores folder, concurrency and sound preferences locally and writes audio files with metadata to the selected folder. The browser, clipboard and any folder synchronization service operate under their own settings.
