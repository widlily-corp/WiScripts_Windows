# WiScripts Windows v2.0.1

## Что нового (RU)
Комплексная полировка выравнивания, отступов, контраста и локализации нативного интерфейса **Windows 11 Pure Mica**:

- **Адаптивные панели и модальные окна**: устранены наложения кнопок в «Оптимизации» (`Сбросить` / `Обновить` на `1280×800`, `980×640` и узких окнах), в «Скриптах» (`Dry-Run` / `От админа` на `980×640`) и в предпросмотре оптимизаций (разделение переключателей и кнопок на две строки).
- **Выровненные таблицы и списки**: фиксированные колонки с обрезкой по ширине и подсказками при наведении в «Диспетчере ресурсов», «Анализаторе дисков», «Пакетах Winget» и «Сетевом экране» (статус `TIME_WAIT` больше не обрезается на `980×640`).
- **Единая геометрия строк и кнопок**:
  - все кнопки `Применить` в «DNS и меню» выровнены в одну вертикальную колонку;
  - бейджи снимков в «Снимках состояния» перенесены левее кнопок `Откатить` / `Удалить`;
  - баннеры в «Активации» и «Точках восстановления» растянуты на полную ширину вровень с `InfoBar`;
  - иконки в `settings_card` выровнены строго по вертикальному центру карточки;
  - исправлена обрезка нижней строки в палитре команд (`Ctrl+K`) и наложение заголовков KPI на `980×640`.
- **Светлая и тёмная темы**: добавлены семантические токены в `GlassTheme` (включая читаемый контраст неактивных кнопок в светлой теме и различимый цвет сегмента Standby-памяти), сбалансированы колонки в «Office (ODT)» и вертикальное выравнивание легенды.
- **Локализация и единообразие**:
  - переведены на русский язык все **46** скриптов библиотеки, категории, уровни риска и коды выхода;
  - исправлены склонения числительных (`21 правило`, `152 записи`, `1 файл / 2 файла / 5 файлов`) и единицы измерения (`ГБ`, `МБ`, `КБ`, `Б`);
  - унифицировано написание `Dry-Run`, расширен блок «Плавность и FPS» в параметрах (добавлен ползунок фонового FPS и живой счётчик).
- **Установщик и OTA**: обновление версий синхронизировано по всем манифестам; подписанное OTA-обновление (`latest.json` + Minisign) доставляется поверх `2.0.0` и `1.8.2` бесшовно.

---

## What's New (EN)
Comprehensive UI alignment, spacing, contrast, and localization polish pass for the native **Windows 11 Pure Mica** desktop app:

- **Responsive toolbars & modals**: resolved button collisions in Optimization (`Reset` / `Refresh` at `1280×800`, `980×640`, and narrow windows), Script Runner (`Dry-Run` / `Elevated` at `980×640`), and the Optimization preview modal (split switches and action buttons onto separate rows).
- **Aligned tables & lists**: fixed-width pixel columns with clipping and tooltips across Resource Governor, Storage Analyzer, Winget Package Manager, and Network Shield (`TIME_WAIT` no longer clips at `980×640`).
- **Consistent row & button geometry**:
  - aligned all 5 DNS `Apply` buttons into one straight vertical column;
  - moved State Engine badges left of `Rollback` / `Delete` actions;
  - stretched Activation and Restore Points banners full-width to match `InfoBar`;
  - vertically centered `settings_card` icons against full card height;
  - fixed Command Palette (`Ctrl+K`) bottom-row clipping and narrow-window KPI header truncation.
- **Light & dark contrast tokens**: moved UI colors into semantic `GlassTheme` tokens (fixing light-mode disabled primary button contrast and separating Standby memory segment color), balanced Office (ODT) columns, and aligned storage legend dots.
- **Localization & consistency**: translated all 46 library script entries, categories, risk levels, and exit codes into Russian; fixed Russian pluralization and localized size units (`ГБ`/`МБ`/`КБ`/`Б`); unified `Dry-Run` casing; added Idle FPS slider and live readout in Settings.
- **Installer & OTA**: all manifests bumped to `2.0.1` for seamless Minisign-verified OTA upgrades from `2.0.0` and `1.8.2`.
