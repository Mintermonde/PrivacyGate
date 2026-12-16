# PrivacyGate · интерфейс

Сборка и проверки из `frontend/` (проверено на Node.js 24):

```powershell
npm.cmd ci
npm.cmd run build
npm.cmd test
npx.cmd playwright install chromium
npm.cmd run test:e2e
```

Для E2E нужна свежая сборка `dist/`. Playwright поднимает локальный preview на `127.0.0.1:4179`, перехватывает все API-вызовы и использует только синтетические данные из `tests/`. Установку Chromium можно пропустить, если нужная версия уже в кэше.

В рабочем режиме Axum раздаёт `frontend/dist/` и `/api/` с одного адреса `http://127.0.0.1:8787`. При запуске через PrivacyGate.cmd или scripts/dev.ps1 локальный сервер открывает одноразовую ссылку. Вкладка хранит проверочный идентификатор в sessionStorage. Сервер требует также HttpOnly cookie. Для ручного входа можно использовать токен оператора. Экспорт JSONL скачивает весь журнал, независимо от локального фильтра.

Типы запросов и ответов в `src/api.ts` соответствуют `docs/API_CONTRACT.md` v1. При изменении серверной схемы сверяйте их с OpenAPI сервера.


## Компоненты интерфейса

В src/bits используются адаптации [Shiny Text](https://reactbits.dev/text-animations/shiny-text), [Thought Line](https://reactbits.dev/micro/thought-line) и [Swipe Row](https://reactbits.dev/c/micro/swipe-row) от React Bits. Galaxy.jsx и Galaxy.css установлены из [реестра Galaxy](https://reactbits.dev/backgrounds/galaxy) командой `npx shadcn@latest add @react-bits/Galaxy-JS-CSS`. Для монохромного Galaxy добавлена пакетная отрисовка звёзд через WebGL2. Ядра и лучи рисуются в полном разрешении, плавный ореол интерполируется из отдельной текстуры. При отсутствии поддержки EXT_color_buffer_float используется исходный шейдер. В светлой теме Daylight использует [Neuro Noise от Paper Shaders](https://shaders.paper.design/neuro-noise) с локальной деформацией и разрывом связей под курсором. В neuroField.ts три текстуры R16F хранят соседние состояния исходного поля. Следующее состояние вычисляется по полосам. На каждом кадре выполняются интерполяция, деформация и окраска в полном разрешении. Без EXT_color_buffer_float используется прямой расчёт. Лицензия Apache 2.0 и уведомление правообладателя включены в public/paper-shaders-LICENSE.txt и public/paper-shaders-NOTICE.txt. Типы для TypeScript описаны в Galaxy.d.ts. На входе и в пустом чате используется общий Backdrop. При наведении на штрихи букв cipherText.ts плавно проявляет сетку точек и шестнадцатеричные символы. При смене темы цвета плавно меняются на самих элементах. В Firefox используется этот переход, в Chromium дополнительно раскрывается круглая маска View Transitions. Новая WebGL-сцена загружается после смены цветов. Текст остаётся в исходной вёрстке. Лицензия приведена в public/react-bits-LICENSE.txt. Эффекты поддерживают уменьшение движения. Шрифт Manrope, иконки и эффекты загружаются локально.
