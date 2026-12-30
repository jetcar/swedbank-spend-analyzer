import type { Amount } from './api-types.js';
import { formatPlanMoney } from './plan-domain.js';
export const messages: Record<string, [string, string]> = {
  'План': ['Plan', 'Plaan'],
  'План месяца': ['Monthly plan', 'Kuu plaan'],
  'Период бюджета': ['Budget period', 'Eelarve periood'],
  'За месяц': ['Per month', 'Kuu kohta'],
  'За неделю': ['Per week', 'Nädala kohta'],
  'За день': ['Per day', 'Päeva kohta'],
  'План, факт и ожидаемый остаток': ['Plan, actuals and expected balance', 'Plaan, tegelik ja oodatav saldo'],
  'Прогноз месяца': ['Monthly forecast', 'Kuu prognoos'],
  'Открыть план': ['Open plan', 'Ava plaan'],
  'На конец месяца': ['At the end of the month', 'Kuu lõpus'],
  'Баланс сейчас': ['Balance now', 'Praegune saldo'],
  'Ещё доходы': ['Income still expected', 'Veel oodatav tulu'],
  'Ещё расходы': ['Spending still expected', 'Veel oodatavad kulud'],
  'Прогноз доступен для текущего месяца. Здесь можно редактировать план и смотреть факт.': ['The forecast is available for the current month. You can edit the plan and view actuals here.', 'Prognoos on saadaval jooksva kuu kohta. Siin saad muuta plaani ja vaadata tegelikke summasid.'],
  'Добавьте отслеживаемый счёт или план, чтобы увидеть прогноз': ['Add a tracked account or plan to see a forecast', 'Prognoosi nägemiseks lisa jälgitav konto või plaan'],
  'Регулярный план': ['Recurring plan', 'Korduv plaan'],
  'Категории повторяются каждый месяц. Бюджет — остаток лимита; платёж — ожидается до оплаты. Отрицательная сумма — доход.': ['Categories repeat every month. Budget uses the unspent allowance; payment stays expected until paid. A negative amount means income.', 'Kategooriad korduvad iga kuu. Eelarve puhul arvestatakse kasutamata osa; makset oodatakse tasumiseni. Negatiivne summa tähendab tulu.'],
  'Только в этом месяце': ['Only this month', 'Ainult sel kuul'],
  'Добавить': ['Add', 'Lisa'],
  'Удалить': ['Delete', 'Kustuta'],
  'Дополнительно к категориям. Не добавляйте сюда расходы, уже включённые в бюджет категории.': ['Additional to category budgets. Do not add expenses already covered by a category budget.', 'Lisaks kategooriate eelarvetele. Ära lisa kulusid, mis on juba kategooria eelarves.'],
  'Разовых расходов и доходов пока нет': ['No one-off expenses or income yet', 'Ühekordseid kulusid ega tulusid veel pole'],
  'Автоматически': ['Automatic', 'Automaatselt'],
  'Ждать остаток': ['Await remainder', 'Oota ülejäänut'],
  'Завершено': ['Completed', 'Lõpetatud'],
  'Платёж': ['Payment', 'Makse'],
  'Тип расчёта': ['Calculation type', 'Arvestuse tüüp'],
  'Статус платежа': ['Payment status', 'Makse olek'],
  'Факт': ['Actual', 'Tegelik'],
  'Ещё ожидается': ['Still expected', 'Veel oodatav'],
  'Связано операций: {count}': ['Linked transactions: {count}', 'Seotud tehinguid: {count}'],
  'Удалить разовый план? Связанные операции сохранятся.': ['Delete this one-off plan? Linked transactions will be kept.', 'Kas kustutada ühekordne plaan? Seotud tehingud säilivad.'],
  'Подходящих операций нет. Их можно связать позже.': ['No matching transactions. You can link them later.', 'Sobivaid tehinguid pole. Neid saab hiljem siduda.'],
  'Изменить разовый план': ['Edit one-off plan', 'Muuda ühekordset plaani'],
  'Разовый расход или доход': ['One-off expense or income', 'Ühekordne kulu või tulu'],
  'Автоматически — завершить после первой операции. Ждать остаток — учитывать частичную оплату. Завершено — больше ничего не ожидается.': ['Automatic completes after the first transaction. Await remainder allows partial payments. Completed means nothing more is expected.', 'Automaatselt lõpetatakse pärast esimest tehingut. Oota ülejäänut arvestab osalisi makseid. Lõpetatud tähendab, et rohkem ei oodata.'],
  'Связанные операции': ['Linked transactions', 'Seotud tehingud'],
  'Операция #{id}': ['Transaction #{id}', 'Tehing #{id}'],
  'Операция больше не подходит этому плану. Снимите отметку, чтобы убрать связь и сохранить.': ['This transaction no longer matches the plan. Uncheck it to remove the link and save.', 'See tehing ei sobi enam plaaniga. Seose eemaldamiseks ja salvestamiseks eemalda märge.'],
  'Выберите операции целиком. Они учтутся здесь, а не в остатке бюджета категории. Снимите отметку, чтобы убрать связь.': ['Select whole transactions. They count here instead of consuming a category budget. Uncheck to unlink.', 'Vali terved tehingud. Need arvestatakse siin ega vähenda kategooria eelarvet. Seose eemaldamiseks eemalda märge.'],
  'Демо': ['Demo', 'Demo'],
  'Не удалось открыть демо. Попробуйте ещё раз.': ['Could not open the demo. Please try again.', 'Demo avamine ebaõnnestus. Proovi uuesti.'],
  'Демо · Sandbox': ['Demo · Sandbox', 'Demo · Sandbox'],
  'Sandbox без сохранения данных. Можно начать заново в любой момент.': ['Sandbox without saved data. Start over at any time.', 'Sandbox ilma andmeid salvestamata. Alusta igal ajal uuesti.'],
  'Данные только в памяти: сброс каждый день в 00:00 UTC или по кнопке. После сброса подключите sandbox и импортируйте всё заново.': ['Data stays in memory only and resets daily at 00:00 UTC or using the button. After a reset, connect the sandbox and import everything again.', 'Andmed on ainult mälus ja lähtestatakse iga päev kell 00:00 UTC või nupuvajutusega. Pärast lähtestamist ühenda sandbox ja impordi kõik uuesti.'],
  'Сбросить демо': ['Reset demo', 'Lähtesta demo'],
  'Выйти из демо': ['Exit demo', 'Välju demost'],
  'Подключить sandbox': ['Connect sandbox', 'Ühenda sandbox'],
  'Подключение sandbox…': ['Connecting sandbox…', 'Sandboxi ühendamine…'],
  'Sandbox не настроен. Нужны ключи приложения Enable Banking в режиме SANDBOX.': ['Sandbox is not configured. Enable Banking SANDBOX application credentials are required.', 'Sandbox ei ole seadistatud. Vaja on Enable Bankingu SANDBOX-rakenduse võtmeid.'],
  'Не удалось подключить sandbox. Попробуйте ещё раз.': ['Could not connect the sandbox. Please try again.', 'Sandboxi ühendamine ebaõnnestus. Proovi uuesti.'],
  'Последняя синхронизация': ['Last synchronization', 'Viimane sünkroonimine'],
  'Ещё не выполнялась': ['Not synchronized yet', 'Pole veel sünkroonitud'],
  'Учитывать в статистике': ['Include in statistics', 'Kaasa statistikasse'],
  'Не учитывается в статистике': ['Excluded from statistics', 'Statistikast välja jäetud'],
  'Отключите для переводов между своими счетами и возвратов. Баланс счёта не изменится.': ['Turn off for transfers between your accounts and repayments. Your account balance will stay the same.', 'Lülita välja oma kontode vaheliste ülekannete ja tagasimaksete puhul. Konto saldo ei muutu.'],
  'Выберите разные категории': ['Choose different categories', 'Vali erinevad kategooriad'],
  'Не удалось сохранить изменения. Попробуйте ещё раз.': ['Could not save changes. Please try again.', 'Muudatuste salvestamine ebaõnnestus. Proovi uuesti.'],
  "К содержимому": ["Skip to content", "Sisu juurde"],
  "Операции": ["Transactions", "Tehingud"],
  "Контрагент": ["Counterparty", "Tehingupool"],
  "Тёмная тема": ["Dark theme", "Tume teema"],
  "Общий баланс": ["Total balance", "Kogusaldo"],
  "По отслеживаемым счетам": ["Across tracked accounts", "Jälgitavatel kontodel"],
  "Все счета": ["All accounts", "Kõik kontod"],
  "Движение денег": ["Cash flow", "Rahavood"],
  "Валюта": ["Currency", "Valuuta"],
  'Введите трёхбуквенный код валюты': ['Enter a three-letter currency code', 'Sisesta kolmetäheline valuutakood'],
  "Доходы": ["Income", "Tulud"],
  "Доходы и расходы по дням выбранного месяца": ["Daily income and spending for the selected month", "Valitud kuu päevased tulud ja kulud"],
  'Период графика': ['Chart period', 'Graafiku periood'],
  '30 дней': ['30 days', '30 päeva'],
  '7 дней': ['7 days', '7 päeva'],
  '3 дня': ['3 days', '3 päeva'],
  '1 день': ['1 day', '1 päev'],
  'Доходы и расходы за выбранный период': ['Income and spending for the selected period', 'Valitud perioodi tulud ja kulud'],
  'Нет операций за выбранный период': ['No transactions for the selected period', 'Valitud perioodil tehinguid pole'],
  "Бюджеты месяца": ["Monthly budgets", "Kuu eelarved"],
  "Все категории": ["All categories", "Kõik kategooriad"],
  "Все операции": ["All transactions", "Kõik tehingud"],
  "Поиск операций…": ["Search transactions…", "Otsi tehinguid…"],
  "Все направления": ["All types", "Kõik tüübid"],
  "Список": ["List", "Loend"],
  "Показать ещё": ["Show more", "Näita rohkem"],
  "Задайте бюджет и следите за планом": ["Set a budget and track your progress", "Määra eelarve ja jälgi plaani täitmist"],
  "Название": ["Name", "Nimi"],
  "Операция": ["Transaction", "Tehing"],
  "Для разделения нужны две активные категории": ["Splitting requires two active categories", "Jagamiseks on vaja kahte aktiivset kategooriat"],
  "Выбор категории заменит разбиение операции": ["Assigning a category will replace the split", "Kategooria määramine asendab tehingu jaotuse"],
  "Всё важное о ваших финансах": ["Your finances at a glance", "Ülevaade sinu rahaasjadest"],
  "Ваши финансы — в одном месте": ["Your finances, all in one place", "Sinu rahaasjad ühes kohas"],

  'Выйти': ['Sign out', 'Logi välja'],
  'Войти': ['Sign in', 'Logi sisse'],
  'Войдите через Passi, чтобы открыть свои финансы.': ['Sign in with Passi to access your finances.', 'Oma rahaasjade vaatamiseks logi sisse Passi kaudu.'],
  'Запомнить это устройство на 30 дней': ['Remember this device for 30 days', 'Jäta see seade 30 päevaks meelde'],
  'Список трат с прошлого месяца': ['Use previous month expenses', 'Kasuta eelmise kuu kulusid'],
  'В прошлом месяце трат в этой категории не было': ['No expenses in this category last month', 'Eelmisel kuul selles kategoorias kulusid polnud'],
  'Оплачено': ['Paid', 'Makstud'],
  'Ожидается': ['Expected', 'Ootel'],
  'Не учитывается': ['Excluded', 'Välja jäetud'],
  'На личном устройстве вход сохранится после закрытия браузера. Кнопка «Выйти» завершит сессию.': ['On your personal device, you will stay signed in after closing the browser. Signing out ends the session.', 'Isiklikus seadmes jääd sisselogituks ka pärast brauseri sulgemist. Väljalogimine lõpetab seansi.'],
  'Войти через Passi': ['Sign in with Passi', 'Logi sisse Passi kaudu'],
  'Конфиденциальность': ['Privacy', 'Privaatsus'],
  'ЛИЧНЫЕ ФИНАНСЫ': ['PERSONAL FINANCE', 'ISIKLIKUD RAHAASJAD'],
  'Анализатор трат': ['Expense analyzer', 'Kulude analüsaator'],
  'Swedbank · локальное приложение': ['Swedbank · local application', 'Swedbank · kohalik rakendus'],
  'Подключить Swedbank': ['Connect Swedbank', 'Ühenda Swedbank'],
  'Синхронизировать': ['Sync', 'Sünkrooni'],
  'Разделы приложения': ['Application sections', 'Rakenduse jaotised'],
  'Обзор': ['Overview', 'Ülevaade'],
  'Категории': ['Categories', 'Kategooriad'],
  'Счета под контролем': ['Accounts', 'Kontod'],
  'Операции за месяц': ['Monthly transactions', 'Kuu tehingud'],
  'Расходы за месяц': ['Monthly spending', 'Kuu kulud'],
  'Расходы к текущей дате': ['Spending to date', 'Kulud tänase seisuga'],
  'Счета': ['Accounts', 'Kontod'],
  'Текущий баланс': ['Current balance', 'Praegune saldo'],
  'Название счёта': ['Account name', 'Konto nimi'],
  'Изменить': ['Edit', 'Muuda'],
  'Изменить баланс: {account}': ['Edit balance: {account}', 'Muuda saldot: {account}'],
  'Новый баланс': ['New balance', 'Uus saldo'],
  'Введите сумму с точностью до двух знаков после запятой': ['Enter an amount with up to two decimal places', 'Sisesta summa kuni kahe komakohaga'],
  'Сохранение…': ['Saving…', 'Salvestamine…'],
  'Новые операции будут менять указанную сумму.': ['New transactions will change this amount.', 'Uued tehingud muudavad seda summat.'],
  'Не удалось сохранить баланс. Попробуйте ещё раз.': ['Could not save the balance. Please try again.', 'Saldo salvestamine ebaõnnestus. Proovi uuesti.'],
  'Выберите, что отслеживать': ['Choose accounts to track', 'Vali jälgitavad kontod'],
  'Загрузка…': ['Loading…', 'Laadimine…'],
  'Менеджмент категорий': ['Category management', 'Kategooriate haldamine'],
  'Бюджеты и активность': ['Budgets and availability', 'Eelarved ja aktiivsus'],
  'Месяц': ['Month', 'Kuu'],
  'Категории трат': ['Expense categories', 'Kulukategooriad'],
  'Назначение и разбор операций': ['Assign and organize transactions', 'Tehingute liigitamine'],
  'Фильтр по описанию…': ['Filter by description…', 'Filtreeri kirjelduse järgi…'],
  'Новая категория': ['New category', 'Uus kategooria'],
  'Название категории': ['Category name', 'Kategooria nimi'],
  'Введите название категории': ['Enter a category name', 'Sisesta kategooria nimi'],
  'Enter — сохранить, Escape — отменить': ['Enter to save, Escape to cancel', 'Enter salvestab, Escape tühistab'],
  'Не удалось переименовать категорию. Проверьте, что имя не занято, и попробуйте ещё раз.': ['Could not rename the category. Check that the name is not already in use and try again.', 'Kategooria nime ei saanud muuta. Kontrolli, et nimi pole juba kasutusel, ja proovi uuesti.'],
  'Выбрать иконку': ['Choose an icon', 'Vali ikoon'],
  'Бюджет': ['Budget', 'Eelarve'],
  'Отрицательный бюджет — ожидаемый доход': ['A negative budget is expected income', 'Negatiivne eelarve tähendab oodatavat tulu'],
  'Ожидаемый доход': ['Expected income', 'Oodatav tulu'],
  'Доходы за месяц': ['Monthly income', 'Kuu tulud'],
  'Доходы к текущей дате': ['Income to date', 'Tulud tänase seisuga'],
  'Осталось заработать {amount}': ['{amount} left to earn', 'Veel teenida {amount}'],
  'План дохода выполнен': ['Income target reached', 'Tulueesmärk täidetud'],
  'Сверх плана {amount}': ['{amount} above target', '{amount} üle eesmärgi'],
  'Получено {earned} из {budget}': ['Received {earned} of {budget}', 'Saadud {earned} / {budget}'],
  'Выполнение плана дохода': ['Income target progress', 'Tulueesmärgi täitmine'],
  '{percent} плана дохода выполнено': ['{percent} of income target reached', '{percent} tulueesmärgist täidetud'],
  'Добавить категорию': ['Add category', 'Lisa kategooria'],
  'Последние операции': ['Latest transactions', 'Viimased tehingud'],
  'Загрузить ещё': ['Load more', 'Laadi veel'],
  'По дням': ['By day', 'Päevade kaupa'],
  'Дата': ['Date', 'Kuupäev'],
  'Всего': ['Total', 'Kokku'],
  'Дата бронирования': ['Booking date', 'Kande kuupäev'],
  'Дата операции': ['Transaction date', 'Tehingu kuupäev'],
  'Дата валютирования': ['Value date', 'Väärtuspäev'],
  'Дата недоступна': ['Date unavailable', 'Kuupäev pole saadaval'],
  'Описание': ['Description', 'Kirjeldus'],
  'Направление': ['Type', 'Liik'],
  'Сумма': ['Amount', 'Summa'],
  'Операций': ['Transactions', 'Tehingud'],
  'Расходы': ['Expenses', 'Kulud'],
  'Логи загрузки': ['Loading log', 'Laadimislogi'],
  'Повторить загрузку': ['Retry loading', 'Proovi uuesti'],
  'Ожидание загрузки…': ['Waiting to load…', 'Laadimise ootel…'],
  'Разделить трату': ['Split expense', 'Jaga kulu'],
  '+ Добавить группу': ['+ Add allocation', '+ Lisa jaotus'],
  'Отмена': ['Cancel', 'Tühista'],
  'Сохранить': ['Save', 'Salvesta'],
  'Язык': ['Language', 'Keel'],
  'Закрыть': ['Close', 'Sulge'],
  'Удалить часть': ['Remove allocation', 'Eemalda jaotus'],
  'Без лимита': ['No limit', 'Piiranguta'],
  'Перерасход {amount}': ['Over budget by {amount}', 'Eelarve ületatud {amount} võrra'],
  'Бюджет исчерпан': ['Budget fully used', 'Eelarve on kasutatud'],
  'Осталось {amount}': ['{amount} remaining', 'Alles {amount}'],
  '{spent} из {budget}': ['{spent} of {budget}', '{spent} / {budget}'],
  'Использование бюджета': ['Budget usage', 'Eelarve kasutus'],
  '{percent} бюджета использовано': ['{percent} of budget used', '{percent} eelarvest kasutatud'],
  'Включена': ['Enabled', 'Aktiivne'],
  'Выключена': ['Disabled', 'Mitteaktiivne'],
  'Вкл.': ['Enabled', 'Aktiivne'],
  'Удалить категорию': ['Delete category', 'Kustuta kategooria'],
  'Автоматическое назначение': ['Automatic assignment', 'Automaatne määramine'],
  'Фраза в описании или получателе': ['Phrase in description or counterparty', 'Fraas kirjelduses või tehingupooles'],
  'Например, CUBE CAFE': ['For example, CUBE CAFE', 'Näiteks CUBE CAFE'],
  'Добавить правило': ['Add rule', 'Lisa reegel'],
  'Удалить правило': ['Delete rule', 'Kustuta reegel'],
  'Правил пока нет': ['No rules yet', 'Reegleid pole veel'],
  'Добавить «{keyword}» как триггер': ['Add “{keyword}” as a trigger', 'Lisa „{keyword}” päästikuna'],
  'В этом месяце категорий нет': ['No categories for this month', 'Sellel kuul kategooriaid pole'],
  'Удалить категорию за этот месяц? Операции станут без категории.': ['Delete this month’s category? Its transactions will become uncategorized.', 'Kas kustutada selle kuu kategooria? Selle tehingud jäävad kategooriata.'],
  'Общий список': ['Uncategorized', 'Kategooriata'],
  'Без категории': ['Uncategorized', 'Kategooriata'],
  'Без описания': ['No description', 'Kirjeldus puudub'],
  'Убрать в общий список': ['Move to uncategorized', 'Eemalda kategooria'],
  'Убрать из категории': ['Remove from category', 'Eemalda kategooriast'],
  'В этой категории пока нет трат': ['No expenses in this category yet', 'Selles kategoorias pole veel kulusid'],
  'Распределено: {total} из {expected}': ['Allocated: {total} of {expected}', 'Jaotatud: {total} / {expected}'],
  'сумма не совпадает': ['amounts do not match', 'summad ei ühti'],
  'часть траты': ['split allocation', 'kulu osa'],
  'Расход': ['Expense', 'Kulu'],
  'Приход': ['Income', 'Tulu'],
  'Нет операций за этот месяц': ['No transactions for this month', 'Sellel kuul tehinguid pole'],
  'Нет операций с датой': ['No transactions with a date', 'Kuupäevaga tehinguid pole'],
  'Счёт {id}': ['Account {id}', 'Konto {id}'],
  'Синхронизация…': ['Syncing…', 'Sünkroonimine…'],
  'Данные обновлены': ['Data updated', 'Andmed uuendatud'],
  'Не удалось обновить данные': ['Could not update data', 'Andmete uuendamine ebaõnnestus'],
  'Не удалось добавить категорию': ['Could not add category', 'Kategooria lisamine ebaõnnestus'],
  'Не удалось загрузить данные': ['Could not load data', 'Andmete laadimine ebaõnnestus'],
  'Загрузка данных остановлена': ['Data loading stopped', 'Andmete laadimine peatus'],
  'ОШИБКА': ['ERROR', 'VIGA'],
  'операции загружаются…': ['loading transactions…', 'tehingute laadimine…'],
  'Swedbank подключён · счетов: {count}': ['Swedbank connected · accounts: {count}', 'Swedbank ühendatud · kontosid: {count}'],
};

export const locales = { ru: 'ru-RU', en: 'en-GB', et: 'et-EE' };
export const HEADER_LOCALES = ['en', 'et', 'ru', 'de', 'fr', 'es'] as const;
export type HeaderLocale = (typeof HEADER_LOCALES)[number];
const LOCALE_COOKIE = 'passi_locale';
const PASSI_LOCALE_KEY = 'passi.locale';

export function normalizeHeaderLocale(value: string | null | undefined): HeaderLocale | null {
  if (typeof value !== 'string') return null;
  const code = value.trim().toLowerCase().split(/[-_]/)[0];
  return (HEADER_LOCALES as readonly string[]).includes(code) ? (code as HeaderLocale) : null;
}

function readLocaleCookie(): HeaderLocale | null {
  if (typeof document === 'undefined' || typeof document.cookie !== 'string') return null;
  for (const part of document.cookie.split(';')) {
    const idx = part.indexOf('=');
    if (idx <= 0) continue;
    if (part.slice(0, idx).trim() === LOCALE_COOKIE) {
      return normalizeHeaderLocale(decodeURIComponent(part.slice(idx + 1).trim()));
    }
  }
  return null;
}

function writeLocaleCookie(code: HeaderLocale) {
  if (typeof document === 'undefined') return;
  try {
    const host = typeof location !== 'undefined' ? location.hostname.toLowerCase() : '';
    const isPassi = host === 'passi.cloud' || host.endsWith('.passi.cloud');
    const domain = isPassi ? '; Domain=.passi.cloud; Secure' : '';
    document.cookie = `${LOCALE_COOKIE}=${encodeURIComponent(code)}; Path=/; Max-Age=31536000; SameSite=Lax${domain}`;
  } catch {
    /* Ignore cookie errors in restricted contexts. */
  }
}

export function normalizeLanguage(value: string | null | undefined): keyof typeof locales {
  return value === 'en' || value === 'et' ? value : 'ru';
}

function headerToAppLanguage(loc: HeaderLocale): keyof typeof locales {
  if (loc === 'ru' || loc === 'et') return loc;
  return 'en';
}

let headerLocale: HeaderLocale = 'ru';
let language: keyof typeof locales = 'ru';
try {
  const fromCookie = readLocaleCookie();
  const fromPassiStorage = normalizeHeaderLocale(globalThis.localStorage?.getItem(PASSI_LOCALE_KEY));
  const fromLegacy = normalizeHeaderLocale(globalThis.localStorage?.getItem('spend-analyzer-language'));
  const detected = fromCookie ?? fromPassiStorage ?? fromLegacy;
  if (detected) {
    headerLocale = detected;
    language = headerToAppLanguage(detected);
  }
} catch { /* Storage may be blocked. */ }

export const getLanguage = () => language;
export const getHeaderLocale = (): HeaderLocale => headerLocale;
export const getLocale = () => locales[language];

const HEADER_AUTH_LABELS: Record<HeaderLocale, { login: string; logout: string }> = {
  en: { login: 'Sign in', logout: 'Sign out' },
  et: { login: 'Logi sisse', logout: 'Logi välja' },
  ru: { login: 'Войти', logout: 'Выйти' },
  de: { login: 'Anmelden', logout: 'Abmelden' },
  fr: { login: 'Connexion', logout: 'Déconnexion' },
  es: { login: 'Iniciar sesión', logout: 'Cerrar sesión' },
};

export function headerAuthLabel(kind: 'login' | 'logout', loc: HeaderLocale = headerLocale): string {
  return HEADER_AUTH_LABELS[loc][kind];
}

export function setHeaderLocale(value: string) {
  const normalized = normalizeHeaderLocale(value) ?? 'en';
  headerLocale = normalized;
  language = headerToAppLanguage(normalized);
  writeLocaleCookie(normalized);
  try {
    globalThis.localStorage?.setItem(PASSI_LOCALE_KEY, normalized);
    globalThis.localStorage?.setItem('spend-analyzer-language', language);
  } catch { /* Selection still works in memory. */ }
}

export function setLanguage(value: string) {
  language = normalizeLanguage(value);
  headerLocale = language;
  writeLocaleCookie(headerLocale);
  try {
    globalThis.localStorage?.setItem(PASSI_LOCALE_KEY, headerLocale);
    globalThis.localStorage?.setItem('spend-analyzer-language', language);
  } catch { /* Selection still works in memory. */ }
}
export function t(key: string, params: Record<string, string | number> = {}): string {
  const text = language === 'ru' ? key : messages[key]?.[language === 'en' ? 0 : 1] ?? key;
  return text.replace(/\{(\w+)\}/g, (match: string, name: string) => String(params[name] ?? match));
}
export const formatMoney = (amount: Amount, currency: string | null = 'EUR') => formatPlanMoney(amount, currency || 'EUR', getLocale()).replace(/^−/, '-');
export const formatDate = (value: string | null | undefined) => value ? new Intl.DateTimeFormat(getLocale()).format(new Date(value)) : '—';
export const formatPercent = (value: number) => new Intl.NumberFormat(getLocale(), { style: 'percent', maximumFractionDigits: 1 }).format(value / 100);
export function transactionCount(count: number) {
  const plural = new Intl.PluralRules(getLocale()).select(count);
  const labels: Partial<Record<Intl.LDMLPluralRule, string>> = language === 'ru' ? { one: 'операция', few: 'операции', many: 'операций', other: 'операции' }
    : language === 'et' ? { one: 'tehing', other: 'tehingut' } : { one: 'transaction', other: 'transactions' };
  return `${new Intl.NumberFormat(getLocale()).format(count)} ${labels[plural] || labels.other}`;
}
export function translatePage(root = document) {
  root.documentElement.lang = language;
  root.title = t('Анализатор трат');
  root.querySelectorAll<HTMLElement>('[data-i18n]').forEach(element => { element.textContent = t(element.dataset.i18n ?? ''); });
  for (const attribute of ['title', 'placeholder', 'aria-label']) {
    root.querySelectorAll(`[data-i18n-${attribute}]`).forEach(element => {
      element.setAttribute(attribute, t(element.getAttribute(`data-i18n-${attribute}`) ?? ''));
    });
  }
}
