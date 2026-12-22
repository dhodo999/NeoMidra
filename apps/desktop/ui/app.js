// SteaMidra desktop library + settings view logic.
const invoke = window.__TAURI__ && window.__TAURI__.core
  ? window.__TAURI__.core.invoke
  : null;
const nativePickers = window.SteaMidraPickers || null;
const homeTargetApi = window.SteaMidraHomeTarget || null;
const tutorialApi = window.SteaMidraTutorial || null;

const grid = document.getElementById("grid");
const statusEl = document.getElementById("status");
const libraryManagedOnly = document.getElementById("library-managed-only");
const searchEl = document.getElementById("search");
const refreshBtn = document.getElementById("refresh");
const toastEl = document.getElementById("toast");
const steamPathEl = document.getElementById("steam-path");
const libraryDiskInfo = document.getElementById("library-disk-info");
const dataDirEl = document.getElementById("data-dir");
const countEl = document.getElementById("count");
const versionEl = document.getElementById("version");
const pageTitle = document.getElementById("page-title");
const pageSubtitle = document.getElementById("page-subtitle");
const sidebarSteamDot = document.getElementById("sidebar-steam-dot");
const sidebarSteamStatus = document.getElementById("sidebar-steam-status");
const sidebarRestartSteam = document.getElementById("sidebar-restart-steam");
const tabHome = document.getElementById("tab-home");
const tabLogs = document.getElementById("tab-logs");
const tabLibrary = document.getElementById("tab-library");
const tabStore = document.getElementById("tab-store");
const tabAdd = document.getElementById("tab-add");
const tabOlder = document.getElementById("tab-older");
const tabFix = document.getElementById("tab-fix");
const tabDownloads = document.getElementById("tab-downloads");
const tabCloud = document.getElementById("tab-cloud");
const tabTools = document.getElementById("tab-tools");
const tabLinuxGuide = document.getElementById("tab-linux-guide");
const tabSettings = document.getElementById("tab-settings");
const viewHome = document.getElementById("view-home");
const viewLogs = document.getElementById("view-logs");
const viewLibrary = document.getElementById("view-library");
const viewStore = document.getElementById("view-store");
const viewAdd = document.getElementById("view-add");
const viewOlder = document.getElementById("view-older");
const viewFix = document.getElementById("view-fix");
const viewQueue = document.getElementById("view-queue");
const viewCloud = document.getElementById("view-cloud");
const viewTools = document.getElementById("view-tools");
const viewLinuxGuide = document.getElementById("view-linux-guide");
const viewSettings = document.getElementById("view-settings");
const settingsList = document.getElementById("settings-list");
const settingsTabs = document.getElementById("settings-tabs");
const settingsPanelTheme = document.getElementById("settings-panel-theme");
const settingsPanelGeneral = document.getElementById("settings-panel-general");
const settingsPanelAbout = document.getElementById("settings-panel-about");
const settingsExportPath = document.getElementById("settings-export-path");
const legacyImportPath = document.getElementById("legacy-import-path");
const legacyImportDetect = document.getElementById("legacy-import-detect");
const legacyImportRun = document.getElementById("legacy-import-run");
const legacyImportOverwrite = document.getElementById("legacy-import-overwrite");
const legacyImportStatus = document.getElementById("legacy-import-status");
const settingsExport = document.getElementById("settings-export");
const settingsImportPath = document.getElementById("settings-import-path");
const settingsImport = document.getElementById("settings-import");
const settingsTransferStatus = document.getElementById("settings-transfer-status");
const settingsTestRyuu = document.getElementById("settings-test-ryuu");
const settingsTestRyuuApi = document.getElementById("settings-test-ryuu-api");
const settingsKeyStatus = document.getElementById("settings-key-status");
const settingsReplayTutorial = document.getElementById("settings-replay-tutorial");
const gbeIdentityPanel = document.getElementById("gbe-identity-panel");
const providerKeysPanel = document.getElementById("provider-keys-panel");
const providerKeysStatus = document.getElementById("provider-keys-status");
const providerRyuuSessionStatus = document.getElementById("provider-ryuu-session-status");
const providerRyuuDiscordLogin = document.getElementById("provider-ryuu-discord-login");
const providerRyuuDiscordLogout = document.getElementById("provider-ryuu-discord-logout");
const settingsAvatarPath = document.getElementById("settings-avatar-path");
const settingsAvatarApply = document.getElementById("settings-avatar-apply");
const settingsAvatarStatus = document.getElementById("settings-avatar-status");
const settingsAvatarPreview = document.getElementById("settings-avatar-preview");
const settingsAvatarPlaceholder = document.getElementById("settings-avatar-placeholder");
const tutorialModal = document.getElementById("tutorial-modal");
const tutorialTitle = document.getElementById("tutorial-title");
const tutorialBody = document.getElementById("tutorial-body");
const tutorialStepCount = document.getElementById("tutorial-step-count");
const tutorialBack = document.getElementById("tutorial-back");
const tutorialNext = document.getElementById("tutorial-next");
const tutorialSkip = document.getElementById("tutorial-skip");
const autobackupInterval = document.getElementById("autobackup-interval");
const autobackupProvider = document.getElementById("autobackup-provider");
const autobackupDest = document.getElementById("autobackup-dest");
const autobackupRemote = document.getElementById("autobackup-remote");
const autobackupRcloneRemotes = document.getElementById("autobackup-rclone-remotes");
const autobackupLoadRemotes = document.getElementById("autobackup-load-remotes");
const autobackupSave = document.getElementById("autobackup-save");
const autobackupRun = document.getElementById("autobackup-run");
const autobackupStatus = document.getElementById("autobackup-status");
const themeFilters = document.getElementById("theme-filters");
const themeGrid = document.getElementById("theme-grid");
const themeBackgroundInput = document.getElementById("theme-background-input");
const themeAccentInput = document.getElementById("theme-accent-input");
const themeApply = document.getElementById("theme-apply");
const themeClear = document.getElementById("theme-clear");
const homeStatGames = document.getElementById("home-stat-games");
const homeStatGamesDetail = document.getElementById("home-stat-games-detail");
const homeStatQueue = document.getElementById("home-stat-queue");
const homeStatQueueDetail = document.getElementById("home-stat-queue-detail");
const homeStatVersion = document.getElementById("home-stat-version");
const homeStatSteam = document.getElementById("home-stat-steam");
const homeStatSteamDetail = document.getElementById("home-stat-steam-detail");
const homeGameCount = document.getElementById("home-game-count");
const homeGameSearch = document.getElementById("home-game-search");
const homeRefreshGames = document.getElementById("home-refresh-games");
const homeGameList = document.getElementById("home-game-list");
const homeSearchRow = document.getElementById("home-search-row");
const homeSourceSteam = document.getElementById("home-source-steam");
const homeSourceOutside = document.getElementById("home-source-outside");
const homeOutsideFields = document.getElementById("home-outside-fields");
const homeOutsidePath = document.getElementById("home-outside-path");
const homeOutsideName = document.getElementById("home-outside-name");
const homeOutsideAppId = document.getElementById("home-outside-appid");
const homeLiveLog = document.getElementById("home-live-log");
const homeOpenLogs = document.getElementById("home-open-logs");
const homeLcStatus = document.getElementById("home-lc-status");
const homeLcSetup = document.getElementById("home-lc-setup");
const homeLcOnline = document.getElementById("home-lc-online");
const homeLcOnlineState = document.getElementById("home-lc-online-state");
const homeLcMultiplayer = document.getElementById("home-lc-multiplayer");
const homeLcVariant = document.getElementById("home-lc-variant");
const homeLcDeactivate = document.getElementById("home-lc-deactivate");
const quickstartTarget = document.getElementById("quickstart-target");
const quickGoldberg = document.getElementById("quick-goldberg");
const quickSteamstub = document.getElementById("quick-steamstub");
const quickSteamauto = document.getElementById("quick-steamauto");
const quickDlc = document.getElementById("quick-dlc");
const quickLetupdates = document.getElementById("quick-letupdates");
const quickCrackfiles = document.getElementById("quick-crackfiles");
const steamautoQuickModal = document.getElementById("steamauto-quick-modal");
const steamautoQuickFull = document.getElementById("steamauto-quick-full");
const steamautoQuickSafe = document.getElementById("steamauto-quick-safe");
const steamautoQuickCancel = document.getElementById("steamauto-quick-cancel");
const umModal = document.getElementById("update-manifests-modal");
const umCount = document.getElementById("um-count");
const umToggleAll = document.getElementById("um-toggle-all");
const umGameList = document.getElementById("um-game-list");
const umRun = document.getElementById("um-run");
const umCancel = document.getElementById("um-cancel");
const letUpdatesModal = document.getElementById("let-updates-modal");
const luCount = document.getElementById("lu-count");
const luToggleAll = document.getElementById("lu-toggle-all");
const luHelperStatus = document.getElementById("lu-helper-status");
const luSearch = document.getElementById("lu-search");
const luGameList = document.getElementById("lu-game-list");
const luHelperAdd = document.getElementById("lu-helper-add");
const luHelperRemove = document.getElementById("lu-helper-remove");
const luSave = document.getElementById("lu-save");
const luCancel = document.getElementById("lu-cancel");
const crackFilesModal = document.getElementById("crack-files-modal");
const crackFilesSubtitle = document.getElementById("crack-files-subtitle");
const crackFilesList = document.getElementById("crack-files-list");
const crackFilesCancel = document.getElementById("crack-files-cancel");
const lumacoreWarningBanner = document.getElementById("lumacore-warning-banner");
const lumacoreWarningText = document.getElementById("lumacore-warning-text");
const lumacoreWarningDowngrade = document.getElementById("lumacore-warning-downgrade");
const steamDowngradeCard = document.getElementById("steam-downgrade-card");
const steamDowngradeState = document.getElementById("steam-downgrade-state");
const steamDowngradeSummary = document.getElementById("steam-downgrade-summary");
const steamDowngradeSelect = document.getElementById("steam-downgrade-version");
const steamDowngradeRefresh = document.getElementById("steam-downgrade-refresh");
const steamDowngradeApply = document.getElementById("steam-downgrade-apply");
const steamDowngradeRestore = document.getElementById("steam-downgrade-restore");
const steamDowngradeLog = document.getElementById("steam-downgrade-log");
const steamDowngradeLogDetails = document.getElementById("steam-downgrade-log-details");
const logFilters = document.getElementById("log-filters");
const logCount = document.getElementById("log-count");
const logCopy = document.getElementById("log-copy");
const logClear = document.getElementById("log-clear");
const logList = document.getElementById("log-list");
const addForm = document.getElementById("add-form");
const addAppId = document.getElementById("add-app-id");
const addName = document.getElementById("add-name");
const addSource = document.getElementById("add-source");
const addLocalField = document.getElementById("add-local-field");
const addLocalPath = document.getElementById("add-local-path");
const addKeyField = document.getElementById("add-key-field");
const addKey = document.getElementById("add-key");
const addPremiumField = document.getElementById("add-ryuu-premium-field");
const addPremium = document.getElementById("add-premium");
const addBuildId = document.getElementById("add-build-id");
const addOutputRoot = document.getElementById("add-output-root");
const addDownloadContent = document.getElementById("add-download-content");
const addQueue = document.getElementById("add-queue");
const addUseCm = document.getElementById("add-use-cm");
const addPinManifests = document.getElementById("add-pin-manifests");
const addWriteAcf = document.getElementById("add-write-acf");
const addSubmit = document.getElementById("add-submit");
const addCancel = document.getElementById("add-cancel");
const addClearLog = document.getElementById("add-clear-log");
const addProgressText = document.getElementById("add-progress-text");
const addProgressBar = document.getElementById("add-progress-bar");
const addTaskName = document.getElementById("add-task-name");
const addTaskAppId = document.getElementById("add-task-appid");
const addTaskState = document.getElementById("add-task-state");
const addLog = document.getElementById("add-log");
const addRecentSelect = document.getElementById("add-recent-select");
const addRecentRefresh = document.getElementById("add-recent-refresh");
const addRecentClear = document.getElementById("add-recent-clear");
const batchFolder = document.getElementById("batch-folder");
const batchScan = document.getElementById("batch-scan");
const batchImport = document.getElementById("batch-import");
const batchList = document.getElementById("batch-list");
const batchLog = document.getElementById("batch-log");
const fixGameSelect = document.getElementById("fix-game-select");
const fixAppId = document.getElementById("fix-app-id");
const fixGameName = document.getElementById("fix-game-name");
const fixGameDir = document.getElementById("fix-game-dir");
const fixEmuRadios = [...document.querySelectorAll('input[name="fix-emu-mode"]')];
const fixGsePanel = document.getElementById("fix-gse-panel");
const fixPlayerName = document.getElementById("fix-player-name");
const fixLanguage = document.getElementById("fix-language");
const fixSteamId = document.getElementById("fix-steam-id");
const fixGseAuth = document.getElementById("fix-gse-auth");
const fixGseUserField = document.getElementById("fix-gse-user-field");
const fixGseUsername = document.getElementById("fix-gse-username");
const fixGsePassField = document.getElementById("fix-gse-pass-field");
const fixGsePassword = document.getElementById("fix-gse-password");
const fixAvatar = document.getElementById("fix-avatar");
const fixSkipDrm = document.getElementById("fix-skip-drm");
const fixAutoSteamstub = document.getElementById("fix-auto-steamstub");
const fixSteamlessExp = document.getElementById("fix-steamless-exp");
const fixGoldbergUpdate = document.getElementById("fix-goldberg-update");
const fixLaunchBat = document.getElementById("fix-launch-bat");
const fixSimpleSettings = document.getElementById("fix-simple-settings");
const fixLinuxNative = document.getElementById("fix-linux-native");
const fixSubmit = document.getElementById("fix-submit");
const fixRestore = document.getElementById("fix-restore");
const fixCheckDrm = document.getElementById("fix-check-drm");
const fixCheckDlc = document.getElementById("fix-check-dlc");
const fixMultiplayer = document.getElementById("fix-multiplayer");
const fixSteamstub = document.getElementById("fix-steamstub");
const fixSteamautoMode = document.getElementById("fix-steamauto-mode");
const fixSteamauto = document.getElementById("fix-steamauto");
const fixCrackGameIndex = document.getElementById("fix-crack-game-index");
const fixCrackFixIndex = document.getElementById("fix-crack-fix-index");
const fixCrackSubmit = document.getElementById("fix-crack-submit");
const fixClearLog = document.getElementById("fix-clear-log");
const fixStatus = document.getElementById("fix-status");
const fixLog = document.getElementById("fix-log");
const fixDlcBox = document.getElementById("fix-dlc-box");
const fixActionButtons = [
  fixSubmit,
  fixRestore,
  fixCheckDrm,
  fixCheckDlc,
  fixMultiplayer,
  fixCrackSubmit,
  fixSteamstub,
  fixSteamauto,
];
const queueStart = document.getElementById("queue-start");
const queuePauseAll = document.getElementById("queue-pause-all");
const queueResumeAll = document.getElementById("queue-resume-all");
const queueClearFinished = document.getElementById("queue-clear-finished");
const queueRequeue = document.getElementById("queue-requeue");
const queueUseCm = document.getElementById("queue-use-cm");
const queueSummary = document.getElementById("queue-summary");
const queueAppId = document.getElementById("queue-app-id");
const queueName = document.getElementById("queue-name");
const queueSource = document.getElementById("queue-source");
const queueEnqueue = document.getElementById("queue-enqueue");
const queueActiveList = document.getElementById("downloads-active-list");
const queueActiveEmpty = document.getElementById("downloads-active-empty");
const queueActiveCount = document.getElementById("downloads-active-count");
const queueQueuedList = document.getElementById("downloads-queue-list");
const queueQueuedEmpty = document.getElementById("downloads-queue-empty");
const queueQueueCount = document.getElementById("downloads-queue-count");
const queueHistoryList = document.getElementById("downloads-history-list");
const queueHistoryEmpty = document.getElementById("downloads-history-empty");
const queueHistoryCount = document.getElementById("downloads-history-count");
const queueClearHistory = document.getElementById("downloads-clear-history");
const queueStatus = document.getElementById("queue-status");
const queueLog = document.getElementById("queue-log");
const storeStatus = document.getElementById("store-status");
const storeQuery = document.getElementById("store-query");
const storeSort = document.getElementById("store-sort");
const storeBlockNsfw = document.getElementById("store-block-nsfw");
const storeSearch = document.getElementById("store-search");
const storeRefreshMetadata = document.getElementById("store-refresh-metadata");
const storeSelectMode = document.getElementById("store-select-mode");
const storeViewGrid = document.getElementById("store-view-grid");
const storeViewList = document.getElementById("store-view-list");
const storeToggleImages = document.getElementById("store-toggle-images");
const storeSelectBar = document.getElementById("store-select-bar");
const storeSelectSource = document.getElementById("store-select-source");
const storeSelectCount = document.getElementById("store-select-count");
const storeSelectAllPage = document.getElementById("store-select-all-page");
const storeSelectClear = document.getElementById("store-select-clear");
const storeSelectDownload = document.getElementById("store-select-download");
const storeDownloadModal = document.getElementById("store-download-modal");
const storeDownloadTitle = document.getElementById("store-download-title");
const storeDownloadSource = document.getElementById("store-download-source");
const storeDownloadLocalField = document.getElementById("store-download-local-field");
const storeDownloadLocalPath = document.getElementById("store-download-local-path");
const storeDownloadManifestField = document.getElementById("store-download-manifest-field");
const storeDownloadManifestFolder = document.getElementById("store-download-manifest-folder");
const storeDownloadRyuuField = document.getElementById("store-download-ryuu-field");
const storeDownloadRyuuPremium = document.getElementById("store-download-ryuu-premium");
const storeDownloadBranchField = document.getElementById("store-download-branch-field");
const storeDownloadBranch = document.getElementById("store-download-branch");
const storeDownloadBranchActions = document.getElementById("store-download-branch-actions");
const storeDownloadRefreshBranches = document.getElementById("store-download-refresh-branches");
const storeDownloadRequestBranch = document.getElementById("store-download-request-branch");
const storeDownloadCrackBanner = document.getElementById("store-download-crack-banner");
const storeDownloadCrackText = document.getElementById("store-download-crack-text");
const storeDownloadCrackOlder = document.getElementById("store-download-crack-older");
const storeDownloadCrackSource = document.getElementById("store-download-crack-source");
const storeDownloadTargetOs = document.getElementById("store-download-target-os");
const storeDownloadDestination = document.getElementById("store-download-destination");
const storeDownloadUseCm = document.getElementById("store-download-use-cm");
const storeDownloadPickDepots = document.getElementById("store-download-pick-depots");
const storeDownloadDepotSummary = document.getElementById("store-download-depot-summary");
const storeDownloadStatus = document.getElementById("store-download-status");
const storeDownloadProgressBar = document.getElementById("store-download-progress-bar");
const storeDownloadLog = document.getElementById("store-download-log");
const storeDownloadLibrary = document.getElementById("store-download-library");
const storeDownloadNative = document.getElementById("store-download-native");
const storeDownloadStop = document.getElementById("store-download-stop");
const storeDownloadClose = document.getElementById("store-download-close");
const depotPickerModal = document.getElementById("depot-picker-modal");
const depotPickerTitle = document.getElementById("depot-picker-title");
const depotPickerLoading = document.getElementById("depot-picker-loading");
const depotPickerEmpty = document.getElementById("depot-picker-empty");
const depotPickerList = document.getElementById("depot-picker-list");
const depotPickerSteamdb = document.getElementById("depot-picker-steamdb");
const depotPickerOk = document.getElementById("depot-picker-ok");
const depotPickerCancel = document.getElementById("depot-picker-cancel");
const depotFilesModal = document.getElementById("depot-files-modal");
const depotFilesTitle = document.getElementById("depot-files-title");
const depotFilesLoading = document.getElementById("depot-files-loading");
const depotFilesEmpty = document.getElementById("depot-files-empty");
const depotFilesList = document.getElementById("depot-files-list");
const depotFilesDeselect = document.getElementById("depot-files-deselect");
const depotFilesOk = document.getElementById("depot-files-ok");
const depotFilesCancel = document.getElementById("depot-files-cancel");
const storeKey = document.getElementById("store-key");
const storeConnect = document.getElementById("store-connect");
const storeDisconnect = document.getElementById("store-disconnect");
const storeCategories = document.getElementById("store-categories");
const storeSummary = document.getElementById("store-summary");
const storeProviderStatus = document.getElementById("store-provider-status");
const storeGrid = document.getElementById("store-grid");
const storePrev = document.getElementById("store-prev");
const storeNext = document.getElementById("store-next");
const storePageLabel = document.getElementById("store-page-label");
const storeLog = document.getElementById("store-log");
const olderGameSelect = document.getElementById("older-game-select");
const olderAppId = document.getElementById("older-app-id");
const olderBuildId = document.getElementById("older-build-id");
const olderGameName = document.getElementById("older-game-name");
const olderLibraryPath = document.getElementById("older-library-path");
const olderHtmlPath = document.getElementById("older-html-path");
const olderImportHtml = document.getElementById("older-import-html");
const olderManifests = document.getElementById("older-manifests");
const olderDownloadContent = document.getElementById("older-download-content");
const olderUseCm = document.getElementById("older-use-cm");
const olderWriteAcf = document.getElementById("older-write-acf");
const olderSubmit = document.getElementById("older-submit");
const olderUnlock = document.getElementById("older-unlock");
const olderOpenSteamdb = document.getElementById("older-open-steamdb");
const olderClearLog = document.getElementById("older-clear-log");
const olderStatus = document.getElementById("older-status");
const olderResult = document.getElementById("older-result");
const olderLog = document.getElementById("older-log");
const cloudAccount = document.getElementById("cloud-account");
const cloudSteam32 = document.getElementById("cloud-steam32");
const cloudSaveId = document.getElementById("cloud-save-id");
const cloudScanLocations = document.getElementById("cloud-scan-locations");
const cloudScanBackups = document.getElementById("cloud-scan-backups");
const cloudStatus = document.getElementById("cloud-status");
const cloudProvider = document.getElementById("cloud-provider");
const cloudBackupRoot = document.getElementById("cloud-backup-root");
const cloudDriveStatus = document.getElementById("cloud-drive-status");
const cloudDriveConnect = document.getElementById("cloud-drive-connect");
const cloudDriveDisconnect = document.getElementById("cloud-drive-disconnect");
const cloudBackupSelected = document.getElementById("cloud-backup-selected");
const cloudRclonePanel = document.getElementById("cloud-rclone-panel");
const cloudRcloneExe = document.getElementById("cloud-rclone-exe");
const cloudRcloneChips = document.getElementById("cloud-rclone-chips");
const cloudProviderSave = document.getElementById("cloud-provider-save");
const cloudRcloneStatus = document.getElementById("cloud-rclone-status");
const cloudRcloneList = document.getElementById("cloud-rclone-list");
const cloudRcloneTest = document.getElementById("cloud-rclone-test");
const cloudRcloneConfig = document.getElementById("cloud-rclone-config");
const cloudRcloneRemotes = document.getElementById("cloud-rclone-remotes");
const cloudCustomApp = document.getElementById("cloud-custom-app");
const cloudCustomPath = document.getElementById("cloud-custom-path");
const cloudCustomSave = document.getElementById("cloud-custom-save");
const cloudCustomClear = document.getElementById("cloud-custom-clear");
const cloudLocationsList = document.getElementById("cloud-locations-list");
const cloudBackupsList = document.getElementById("cloud-backups-list");
const cloudBackupProgress = document.getElementById("cloud-backup-progress");
const cloudBackupProgressLabel = document.getElementById("cloud-backup-progress-label");
const cloudBackupProgressCount = document.getElementById("cloud-backup-progress-count");
const cloudBackupProgressFill = document.getElementById("cloud-backup-progress-fill");
const cloudBackupProgressOk = document.getElementById("cloud-backup-progress-ok");
const cloudBackupProgressFail = document.getElementById("cloud-backup-progress-fail");
const cloudLog = document.getElementById("cloud-log");
const toolsGameSelect = document.getElementById("tools-game-select");
const toolsAppId = document.getElementById("tools-app-id");
const toolsGameDir = document.getElementById("tools-game-dir");
const toolsDlcIds = document.getElementById("tools-dlc-ids");
const toolsUnlocker = document.getElementById("tools-unlocker");
const toolsDlcCheck = document.getElementById("tools-dlc-check");
const toolsDlcInstall = document.getElementById("tools-dlc-install");
const toolsDlcUninstall = document.getElementById("tools-dlc-uninstall");
const toolsDlcStatusEl = document.getElementById("tools-dlc-status");
const toolsLinuxStatusEl = document.getElementById("tools-linux-status");
const toolsLinuxSetup = document.getElementById("tools-linux-setup");
const toolsLinuxFixHash = document.getElementById("tools-linux-fix-hash");
const toolsLinuxBlockUpdates = document.getElementById("tools-linux-block-updates");
const toolsLinuxUnblockUpdates = document.getElementById("tools-linux-unblock-updates");
const toolsLinuxPermissions = document.getElementById("tools-linux-permissions");
const toolsLinuxFlatRepair = document.getElementById("tools-linux-flat-repair");
const toolsLinuxGamingMode = document.getElementById("tools-linux-gaming-mode");
const toolsLinuxSafeMode = document.getElementById("tools-linux-safe-mode");
const toolsClearLog = document.getElementById("tools-clear-log");
const toolsLog = document.getElementById("tools-log");
const toolsApplistInput = document.getElementById("tools-applist-input");
const toolsApplistAdd = document.getElementById("tools-applist-add");
const toolsApplistRemove = document.getElementById("tools-applist-remove");
const toolsApplistRefresh = document.getElementById("tools-applist-refresh");
const toolsApplistStatus = document.getElementById("tools-applist-status");
const toolsApplistList = document.getElementById("tools-applist-list");
const toolsOpenLinuxGuide = document.getElementById("tools-open-linux-guide");
const toolsUpdatesStatus = document.getElementById("tools-updates-status");
const toolsUpdatesBlock = document.getElementById("tools-updates-block");
const toolsUpdatesUnblock = document.getElementById("tools-updates-unblock");
const toolsLetupdatesAppid = document.getElementById("tools-letupdates-appid");
const toolsLetupdatesCheck = document.getElementById("tools-letupdates-check");
const toolsLetupdatesEnable = document.getElementById("tools-letupdates-enable");
const toolsLetupdatesDisable = document.getElementById("tools-letupdates-disable");
const toolsLetupdatesStatus = document.getElementById("tools-letupdates-status");
const toolsVdfPath = document.getElementById("tools-vdf-path");
const toolsVdfExtract = document.getElementById("tools-vdf-extract");
const toolsVdfOut = document.getElementById("tools-vdf-out");
const toolsRestartSteam = document.getElementById("tools-restart-steam");
const toolsContextInstall = document.getElementById("tools-context-install");
const toolsContextUninstall = document.getElementById("tools-context-uninstall");
const toolsProviderUpdate = document.getElementById("tools-provider-update");
const toolsProviderSubmit = document.getElementById("tools-provider-submit");
const toolsProviderReset = document.getElementById("tools-provider-reset");
const toolsUpdateManifests = document.getElementById("tools-update-manifests");
const toolsProviderStatus = document.getElementById("tools-provider-status");
const toolsUtilityClearLog = document.getElementById("tools-utility-clear-log");
const utilityLog = document.getElementById("utility-log");
const updateBadge = document.getElementById("update-badge");
const shellVersion = document.getElementById("shell-version");
const updateCheck = document.getElementById("update-check");
const updateStatus = document.getElementById("update-status");
const updateResult = document.getElementById("update-result");
const uriStatusEl = document.getElementById("uri-status");
const uriRegister = document.getElementById("uri-register");
const uriUnregister = document.getElementById("uri-unregister");

let games = [];
let libraryReady = false;
let libraryStatus = "loading";
let libraryError = "";
let libraryLiveRunning = false;
let libraryRevision = 0;
let libraryCacheTimestamp = 0;
let queueStatLoaded = false;
let steamDowngradeLoaded = false;
const LIBRARY_CACHE_KEY = "steamidra:library-cache:v1";
let settingsFields = [];
let currentView = "home";
let globalLogs = [];
let logFilter = "all";
let currentSettingsTab = "theme";
let themeFilter = "all";
let currentTheme = "dark";
let customBackground = "";
let customAccent = "";
const THEMES = [
  { id: "dark", name: "Precision Dark", group: "dark", bg: "#121413", accent: "#4edea3" },
  { id: "nord", name: "Nord", group: "dark", bg: "#2e3440", accent: "#88c0d0" },
  { id: "dracula", name: "Dracula", group: "dark", bg: "#282a36", accent: "#bd93f9" },
  { id: "amoled", name: "AMOLED", group: "dark", bg: "#000000", accent: "#9b6cff" },
  { id: "cherry", name: "Cherry", group: "dark", bg: "#1a0a0a", accent: "#e84040" },
  { id: "sunset", name: "Sunset", group: "dark", bg: "#1a0f0a", accent: "#e88040" },
  { id: "forest", name: "Forest", group: "dark", bg: "#0a1a0a", accent: "#40e840" },
  { id: "cyberpunk", name: "Cyberpunk", group: "dark", bg: "#0a0a1a", accent: "#ff006a" },
  { id: "pink", name: "Pink", group: "dark", bg: "#1a0a18", accent: "#e84393" },
  { id: "grape", name: "Grape", group: "dark", bg: "#120a1a", accent: "#8040e8" },
  { id: "light", name: "Light", group: "light", bg: "#f9f9f7", accent: "#006c49" },
  { id: "pastel", name: "Pastel", group: "light", bg: "#faf0e6", accent: "#c76d3f" },
];
const PAGE_META = {
  home: { title: "Welcome to SteaMidra", subtitle: "Steam game setup and manifest tool" },
  store: { title: "Store", subtitle: "Browse and download games" },
  library: { title: "Library", subtitle: "Your downloaded and installed games" },
  add: { title: "Add Game", subtitle: "Install Lua, manifests and optionally content" },
  older: { title: "Downgrade Game", subtitle: "Pin an installed game to an older build using a SteamDB Build ID" },
  fix: { title: "Fix Game", subtitle: "Apply emulators, remove SteamStub DRM, and manage DLC" },
  queue: { title: "Downloads", subtitle: "Active downloads, queue controls, and history" },
  cloud: { title: "Cloud Saves", subtitle: "Backup and restore Steam and emulator save files" },
  tools: { title: "Tools & Linux Setup", subtitle: "DLC unlockers and Linux maintenance actions" },
  "linux-guide": { title: "Linux Guide", subtitle: "SLSsteam setup, SteamOS Gaming Mode, and troubleshooting" },
  settings: { title: "Settings", subtitle: "Configure SteaMidra preferences, API keys, themes and backups" },
  logs: { title: "Logs", subtitle: "Diagnostic output and runtime event stream" },
};
let toastTimer = null;
let activeAddAppId = null;
let activeAddCancelling = false;
let queueView = { items: [], paused: false, concurrency: 3 };
let queueHistory = [];
let queueRunning = false;
let olderRunning = false;
let cloudBusy = false;
let cloudDriveConnected = false;
let cloudInitialized = false;
let cloudSettingsLoaded = false;
let cloudEntries = [];
let cloudBackupGames = [];
let cloudActiveProvider = "local";
const cloudProviderRoots = { local: "", rclone: "", gdrive_api: "" };
let toolsBusy = false;
let appUpdateStatus = null;
let uriStatus = null;
let shellBusy = false;
let lumacoreBusy = false;
let lumacoreStatus = null;
let appPlatform = "windows";
let setupReady = true;
let steamDowngradeBusy = false;
let steamDowngradeVersions = [];
let homeSelectedGame = null;
let homeSteamSelectedGame = null;
let homeSourceMode = "steam";
let tutorialIndex = 0;
let tutorialHighlight = null;
let tutorialTimer = null;
let letUpdatesGames = [];
let letUpdatesHelperExists = false;
let steamautoQuickResolve = null;
let crackCandidateResolve = null;
let batchFiles = [];
let utilityBusy = false;
let i18nLanguageOptions = [];
const i18nState = {
  translations: {},
  language: "en",
  requested: "en",
  observer: null,
  textState: new WeakMap(),
  attrState: new WeakMap(),
};
const I18N_SKIP_TAGS = new Set(["SCRIPT", "STYLE", "PRE", "CODE", "TEXTAREA"]);
let storeState = {
  page: 0,
  perPage: 20,
  query: "",
  sortBy: "oldest",
  tag: "",
  blockNsfw: true,
  viewMode: "grid",
  imagesHidden: false,
  selectMode: false,
  total: 0,
  games: [],
  hasFallbackData: false,
  hasHubcap: false,
  loaded: false,
  loading: false,
  error: "",
};
const storeSelection = new Map();
const storeCustomPicks = new Map();
let storeDownloadGame = null;
let storeDownloadRunning = false;
let storeDownloadBranchesAppId = "";
let legacyImportChecked = false;
const STORE_TARGET_OS_OPTIONS = [
  { value: "windows", label: "Windows" },
  { value: "linux", label: "Linux" },
  { value: "all", label: "All depots" },
  { value: "custom", label: "Custom depots..." },
];
let storeDepotList = [];
let storeDepotAppId = "";
let storeDepotGameName = "";
let depotExplorerAppId = "";
let depotExplorerDepotId = "";
let depotExplorerTree = null;
let depotExplorerSelected = new Set();
let depotExplorerDirty = false;

function setStatus(message, isError = false) {
  statusEl.textContent = message;
  statusEl.className = isError ? "error" : "";
  statusEl.style.display = message ? "block" : "none";
}

function showToast(message) {
  toastEl.textContent = message;
  toastEl.classList.add("show");
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => toastEl.classList.remove("show"), 4200);
}

function reportPickerError(err) {
  recordGlobalLog(`[picker] ${err}`, "ui");
  showToast(`Picker failed: ${err}`);
}

function initNativePickers() {
  if (!nativePickers) return;
  const pickedHandlers = {
    "theme-background-input": () => handleThemeApply(),
    "home-outside-path": () => syncHomeOutsideTarget(true),
    "settings-avatar-path": () => previewAvatarPathInput(),
  };
  for (const [id, spec] of Object.entries(nativePickers.PICKER_SPECS)) {
    const input = document.getElementById(id);
    if (!input) continue;
    nativePickers.attachPickerButton(input, spec, {
      onPicked: pickedHandlers[id],
      onError: reportPickerError,
    });
  }
}

function switchView(view) {
  currentView = view;
  viewHome.hidden = view !== "home";
  viewLogs.hidden = view !== "logs";
  viewLibrary.hidden = view !== "library";
  viewStore.hidden = view !== "store";
  viewAdd.hidden = view !== "add";
  viewOlder.hidden = view !== "older";
  viewFix.hidden = view !== "fix";
  viewQueue.hidden = view !== "queue";
  viewCloud.hidden = view !== "cloud";
  viewTools.hidden = view !== "tools";
  viewLinuxGuide.hidden = view !== "linux-guide";
  viewSettings.hidden = view !== "settings";
  tabHome.classList.toggle("active", view === "home");
  tabLogs.classList.toggle("active", view === "logs");
  tabLibrary.classList.toggle("active", view === "library");
  tabStore.classList.toggle("active", view === "store");
  tabAdd.classList.toggle("active", view === "add");
  tabOlder.classList.toggle("active", view === "older");
  tabFix.classList.toggle("active", view === "fix");
  tabDownloads.classList.toggle("active", view === "queue");
  tabCloud.classList.toggle("active", view === "cloud");
  tabTools.classList.toggle("active", view === "tools");
  tabLinuxGuide.classList.toggle("active", view === "linux-guide");
  tabSettings.classList.toggle("active", view === "settings");
  const meta = PAGE_META[view] || PAGE_META.home;
  pageTitle.textContent = t(meta.title);
  pageSubtitle.textContent = t(meta.subtitle);
  searchEl.style.display = view === "library" ? "" : "none";
  refreshBtn.style.display = view === "library" || view === "home" ? "" : "none";
  if (view === "home") refreshHome();
  if (view === "logs") renderLogs();
  if (view === "settings") loadSettings();
  if (view === "store") initStoreView();
  if (view === "older") populateOlderGames();
  if (view === "cloud") initCloudView();
  if (view === "tools") initToolsView();
  if (view === "fix") {
    populateFixGames();
    loadFixGseIdentity();
  }
  if (view === "queue") loadQueue();
  if (view === "settings") loadShellStatus();
  updateSetupGateVisibility();
}

function visibleGames() {
  const query = searchEl.value.trim().toLowerCase();
  const managedOnly = libraryManagedOnly ? libraryManagedOnly.checked : false;
  const pool = managedOnly ? games.filter((game) => game.steamidra_managed) : games;
  if (!query) return pool;
  return pool.filter((game) => {
    const name = String(game.name || "").toLowerCase();
    const id = String(game.app_id || "");
    return name.includes(query) || id.includes(query);
  });
}

function makeButton(label, className, onClick) {
  const button = document.createElement("button");
  button.textContent = label;
  if (className) button.className = className;
  button.addEventListener("click", onClick);
  return button;
}

function makeSkeletonLine(extraClass = "") {
  const line = document.createElement("span");
  line.className = `skeleton skeleton-line${extraClass ? ` ${extraClass}` : ""}`;
  return line;
}

function appendLibrarySkeletons(count = 6) {
  for (let index = 0; index < count; index += 1) {
    const card = document.createElement("article");
    card.className = "card skeleton-card";
    const cover = document.createElement("div");
    cover.className = "cover skeleton";
    card.appendChild(cover);
    const body = document.createElement("div");
    body.className = "body";
    body.append(
      makeSkeletonLine(),
      makeSkeletonLine("short"),
      makeSkeletonLine("tiny"),
      makeSkeletonLine("short")
    );
    card.appendChild(body);
    grid.appendChild(card);
  }
}

function appendStoreSkeletons(count = 6) {
  for (let index = 0; index < count; index += 1) {
    const card = document.createElement("article");
    card.className = "card skeleton-card";
    const cover = document.createElement("div");
    cover.className = "cover skeleton";
    card.appendChild(cover);
    const body = document.createElement("div");
    body.className = "body";
    body.append(
      makeSkeletonLine(),
      makeSkeletonLine("short"),
      makeSkeletonLine("tiny"),
      makeSkeletonLine("short")
    );
    card.appendChild(body);
    storeGrid.appendChild(card);
  }
}

function appendHomeSkeletons(count = 2) {
  for (let index = 0; index < count; index += 1) {
    const row = document.createElement("div");
    row.className = "home-skeleton-row skeleton-row";
    row.append(makeSkeletonLine(), makeSkeletonLine("short"));
    homeGameList.appendChild(row);
  }
}

function resetLibraryCoverObserver() {
  if (libraryCoverObserver) {
    libraryCoverObserver.disconnect();
    libraryCoverObserver = null;
  }
}

function render() {
  resetLibraryCoverObserver();
  grid.replaceChildren();
  if (!libraryReady && libraryStatus === "loading" && !games.length) {
    grid.setAttribute("aria-busy", "true");
    countEl.textContent = "Loading...";
    appendLibrarySkeletons();
    return;
  }
  grid.setAttribute("aria-busy", "false");
  const rows = visibleGames();
  countEl.textContent = `${games.length} game${games.length === 1 ? "" : "s"}`;
  if (!rows.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    if (!libraryReady && libraryStatus === "error" && !games.length) {
      countEl.textContent = "—";
      empty.textContent = "Could not load your library. Click Refresh to retry.";
    } else {
      empty.textContent = games.length
        ? "No games match your search."
        : "No games found in your Steam libraries.";
    }
    grid.appendChild(empty);
    return;
  }
  for (const game of rows) {
    const card = document.createElement("article");
    card.className = "card";

    const cover = document.createElement("div");
    cover.className = "cover";
    const placeholder = document.createElement("span");
    placeholder.textContent = "No cover";
    cover.appendChild(placeholder);
    const image = document.createElement("img");
    image.alt = `${game.name} cover`;
    image.style.display = "none";
    image.dataset.appId = String(game.app_id);
    image.addEventListener("load", () => {
      image.style.display = "block";
      placeholder.style.display = "none";
    });
    cover.appendChild(image);

    const badge = document.createElement("span");
    badge.className = "badge";
    if (game.steamidra_managed) {
      badge.classList.add("managed");
      badge.textContent = game.installed ? "Managed" : "Injected";
    } else {
      badge.textContent = game.installed ? "Installed" : "Unknown";
    }
    cover.appendChild(badge);
    card.appendChild(cover);

    const body = document.createElement("div");
    body.className = "body";

    const name = document.createElement("div");
    name.className = "name";
    name.textContent = game.name || `App ${game.app_id}`;
    body.appendChild(name);

    const id = document.createElement("div");
    id.className = "id";
    id.textContent = `App ID ${game.app_id}`;
    body.appendChild(id);

    const path = document.createElement("div");
    path.className = "path";
    path.textContent = game.path || "Not installed on disk";
    body.appendChild(path);

    const actions = document.createElement("div");
    actions.className = "actions";
    actions.appendChild(
      makeButton(
        game.installed ? "Play via Steam" : "Install in Steam",
        "primary",
        () => openSteamUrl(game.installed ? "rungameid" : "install", game.app_id, game.name)
      )
    );
    if (game.installed) {
      actions.appendChild(
        makeButton("Start Menu entry", "", () => createStartMenuEntry(game))
      );
    }
    if (game.installed && game.steamidra_managed) {
      actions.appendChild(
        makeButton("Fix ACF", "", () => lureFixAcf(game))
      );
    }
    if (game.installed) {
      actions.appendChild(
        makeButton("Check update", "", () => checkGameUpdate(game))
      );
    }
    if (game.path) {
      actions.appendChild(
        makeButton("Open folder", "", () => openFolder(game))
      );
    }
    actions.appendChild(
      makeButton("Remove", "danger", () => removeGame(game, "lua"))
    );
    if (game.installed) {
      actions.appendChild(
        makeButton("Delete files", "danger", () => removeGame(game, "full"))
      );
    }
    body.appendChild(actions);
    card.appendChild(body);
    grid.appendChild(card);
    observeLibraryCover(image);
  }
}

let libraryCoverObserver = null;

async function loadLibraryCover(image) {
  if (!invoke || !image) return;
  const appId = image.dataset.appId;
  if (!appId || image.dataset.coverLoading === "1" || image.dataset.coverLoaded === "1") {
    return;
  }
  image.dataset.coverLoading = "1";
  try {
    const dataUrl = await invoke("get_cover", {
      appId,
      download: true,
    });
    if (dataUrl && image.isConnected) {
      image.src = dataUrl;
      image.dataset.coverLoaded = "1";
    }
  } catch (err) {
    console.debug("cover failed", appId, err);
  } finally {
    delete image.dataset.coverLoading;
  }
}

function observeLibraryCover(image) {
  if (!image || !image.dataset.appId) return;
  if (!("IntersectionObserver" in window)) {
    loadLibraryCover(image);
    return;
  }
  // The img stays display:none until its data URL loads, so observe the visible cover box instead.
  const target = image.parentElement || image;
  if (!libraryCoverObserver) {
    libraryCoverObserver = new IntersectionObserver(
      (entries, observer) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          observer.unobserve(entry.target);
          const img = entry.target.matches?.("img[data-app-id]")
            ? entry.target
            : entry.target.querySelector("img[data-app-id]");
          if (img) loadLibraryCover(img);
        }
      },
      { rootMargin: "200px" }
    );
  }
  libraryCoverObserver.observe(target);
}

function loadCovers() {
  if (!invoke) return;
  for (const image of grid.querySelectorAll("img[data-app-id]")) {
    observeLibraryCover(image);
  }
}

async function refreshLibraryDiskInfo() {
  if (!invoke || !libraryDiskInfo) return;
  try {
    const usage = await invoke("get_disk_usage", { path: null });
    libraryDiskInfo.textContent = `${formatBytes(usage.free)} free of ${formatBytes(usage.total)}`;
  } catch (err) {
    libraryDiskInfo.textContent = "";
  }
}

function saveLibraryCache() {
  try {
    localStorage.setItem(
      LIBRARY_CACHE_KEY,
      JSON.stringify({ timestamp: Date.now(), games })
    );
  } catch (err) {
    console.debug("library cache save failed", err);
  }
}

function restoreCachedLibrary() {
  try {
    const raw = localStorage.getItem(LIBRARY_CACHE_KEY);
    if (!raw) return false;
    const parsed = JSON.parse(raw);
    if (!parsed || !Array.isArray(parsed.games) || !parsed.games.length) return false;
    games = parsed.games;
    libraryCacheTimestamp = Number(parsed.timestamp || 0);
    libraryStatus = "refreshing";
    return true;
  } catch (err) {
    console.debug("library cache restore failed", err);
    return false;
  }
}

function setLibraryBusy(busy) {
  for (const button of [refreshBtn, homeRefreshGames]) {
    if (!button) continue;
    button.disabled = busy;
    button.classList.toggle("is-loading", busy);
    button.setAttribute("aria-busy", busy ? "true" : "false");
  }
}

async function startBackgroundLibraryRefresh() {
  if (!invoke) return;
  if (libraryLiveRunning) return;
  libraryLiveRunning = true;
  const revision = libraryRevision;
  try {
    const enriched = await invoke("scan_library");
    if (revision !== libraryRevision) return;
    const changed =
      Array.isArray(enriched) && JSON.stringify(enriched) !== JSON.stringify(games);
    if (changed) {
      games = enriched;
      saveLibraryCache();
      populateFixGames();
      render();
      if (typeof refreshHome === "function") refreshHome();
      if (games.length) loadCovers();
    }
    libraryStatus = "ready";
    if (!games.length) {
      setStatus("No games found in your Steam libraries.");
    } else {
      setStatus("");
    }
  } catch (err) {
    console.debug("background library refresh failed", err);
    if (revision === libraryRevision) {
      libraryStatus = "ready";
      if (currentView === "library") {
        setStatus(
          games.length
            ? "Showing local library — official names refresh failed."
            : `Library scan failed: ${err}`,
          !games.length
        );
      }
    }
  } finally {
    libraryLiveRunning = false;
    if (revision === libraryRevision) {
      if (typeof refreshHome === "function") refreshHome();
    } else if (libraryStatus === "refreshing" && invoke) {
      startBackgroundLibraryRefresh();
    }
  }
}

async function loadLibrary(options = {}) {
  const live = !(options && options.live === false);
  if (!invoke) {
    setStatus("Tauri runtime unavailable - run inside the desktop shell.", true);
    return;
  }
  const revision = ++libraryRevision;
  setLibraryBusy(true);
  if (!libraryReady && !games.length) {
    libraryStatus = "loading";
    setStatus("Scanning Steam libraries...");
    render();
    renderHomeGames();
    updateQuickstartTarget();
  }
  try {
    const localGames = await invoke("scan_library_local");
    if (revision !== libraryRevision) return;
    games = Array.isArray(localGames) ? localGames : [];
    libraryReady = true;
    libraryError = "";
    libraryStatus = live ? "refreshing" : "ready";
    saveLibraryCache();
    populateFixGames();
    render();
    refreshLibraryDiskInfo();
    if (typeof refreshHome === "function") refreshHome();
    if (games.length) {
      setStatus(live ? "Library loaded — refreshing official names..." : "");
      loadCovers();
    } else {
      setStatus("No games found in your Steam libraries.");
    }
    if (live) startBackgroundLibraryRefresh();
  } catch (err) {
    if (revision !== libraryRevision) return;
    libraryError = String(err);
    libraryReady = games.length > 0;
    libraryStatus = "error";
    setStatus(`Library scan failed: ${err}`, true);
    render();
    refreshHomeStats();
    updateQuickstartTarget();
  } finally {
    if (revision === libraryRevision) setLibraryBusy(false);
  }
}

function i18nTranslateString(value) {
  if (typeof value !== "string") return value;
  const match = value.match(/^(\s*)([\s\S]*?)(\s*)$/);
  const source = match ? match[2] : value;
  if (!source) return value;
  const translated = i18nState.translations[source];
  if (translated === undefined) return value;
  return match ? match[1] + translated + match[3] : translated;
}

function translateTextNode(node) {
  const state = i18nState.textState.get(node);
  let current = state;
  if (!current || node.nodeValue !== current.applied) {
    current = { source: node.nodeValue, applied: node.nodeValue };
  }
  const translated = i18nTranslateString(current.source);
  current.applied = translated;
  i18nState.textState.set(node, current);
  if (node.nodeValue !== translated) node.nodeValue = translated;
}

function translateAttribute(el, attr) {
  if (!el.hasAttribute(attr)) return;
  const states = i18nState.attrState.get(el) || {};
  const currentValue = el.getAttribute(attr);
  let state = states[attr];
  if (!state || currentValue !== state.applied) {
    state = { source: currentValue, applied: currentValue };
  }
  const translated = i18nTranslateString(state.source);
  state.applied = translated;
  states[attr] = state;
  i18nState.attrState.set(el, states);
  if (currentValue !== translated) el.setAttribute(attr, translated);
}

function translateElement(el) {
  if (!el || el.nodeType !== 1) return;
  if (I18N_SKIP_TAGS.has(el.tagName)) return;
  for (const attr of ["data-tooltip", "title", "placeholder", "aria-label"]) {
    if (attr === "placeholder" && el.hasAttribute("data-i18n-placeholder")) continue;
    translateAttribute(el, attr);
  }
  if (el.hasAttribute("data-i18n")) return;
  for (const node of Array.from(el.childNodes)) {
    if (node.nodeType === 3 && node.nodeValue.trim()) translateTextNode(node);
  }
}

function applyI18nToDom() {
  document.querySelectorAll("[data-i18n]").forEach((el) => {
    const key = el.getAttribute("data-i18n");
    el.textContent = i18nState.translations[key] || key;
  });
  document.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
    const key = el.getAttribute("data-i18n-placeholder");
    el.placeholder = i18nState.translations[key] || key;
  });
  document.querySelectorAll("body, body *").forEach(translateElement);
}

function startI18nObserver() {
  if (i18nState.observer || !document.body || typeof MutationObserver === "undefined") return;
  i18nState.observer = new MutationObserver((mutations) => {
    for (const mutation of mutations) {
      for (const node of Array.from(mutation.addedNodes)) {
        if (node.nodeType === 3 && node.parentElement) {
          translateElement(node.parentElement);
        } else if (node.nodeType === 1) {
          translateElement(node);
          node.querySelectorAll("*").forEach(translateElement);
        }
      }
    }
  });
  i18nState.observer.observe(document.body, { childList: true, subtree: true });
}

function t(key) {
  return i18nState.translations[key] || key;
}

async function applyLanguage(language) {
  if (!invoke) return;
  try {
    const bundle = await invoke("i18n_bundle", { language });
    i18nState.translations = bundle.translations || {};
    i18nState.language = bundle.language || "en";
    i18nState.requested = bundle.requested || language;
    applyI18nToDom();
    document.documentElement.setAttribute("dir", bundle.rtl ? "rtl" : "ltr");
    document.documentElement.setAttribute("lang", i18nState.language);
    startI18nObserver();
  } catch (err) {
    console.debug("i18n bundle failed", err);
  }
}

async function initI18n() {
  if (!invoke) return;
  try {
    i18nLanguageOptions = await invoke("i18n_languages");
  } catch (err) {
    console.debug("i18n languages failed", err);
    i18nLanguageOptions = [
      { code: "en", label: "English" },
      { code: "Auto", label: "Auto" },
    ];
  }
  let language = "en";
  try {
    const stored = await invoke("get_setting", { key: "language" });
    if (stored) language = stored;
  } catch (err) {
    console.debug("language setting failed", err);
  }
  await applyLanguage(language || "en");
}

async function refreshInfo() {
  if (!invoke) return;
  try {
    const info = await invoke("app_info");
    steamPathEl.textContent = info.steam_path || "(not detected)";
    dataDirEl.textContent = info.data_dir || "(unknown)";
    versionEl.textContent = `v${info.version}`;
    shellVersion.textContent = `SteaMidra v${info.version}`;
    homeStatVersion.textContent = `v${info.version}`;
    const hasSteam = Boolean(info.steam_path);
    sidebarSteamDot.classList.toggle("ok", hasSteam);
    sidebarSteamStatus.textContent = hasSteam ? "Steam connected" : "Steam not detected";
    homeStatSteam.textContent = hasSteam ? "Connected" : "Missing";
    homeStatSteamDetail.textContent = info.steam_path || "(not detected)";
    appPlatform = info.platform || appPlatform;
    if (tabLinuxGuide) tabLinuxGuide.hidden = appPlatform !== "linux";
    if (steamDowngradeCard) steamDowngradeCard.hidden = appPlatform !== "windows";
    if (appPlatform !== "windows" && lumacoreWarningBanner) lumacoreWarningBanner.hidden = true;
    applySetupGate();
  } catch (err) {
    console.debug("app_info failed", err);
  }
}

function normalizeHex(value) {
  const trimmed = String(value || "").trim();
  return /^#[0-9a-fA-F]{6}$/.test(trimmed) ? trimmed : "";
}

function pathToFileUrl(path) {
  if (!path) return "";
  if (/^file:/i.test(path)) return path;
  return "file:///" + String(path).replace(/\\/g, "/").replace(/^\/+/, "");
}

function applyTheme(themeId) {
  const found = THEMES.some((theme) => theme.id === themeId) ? themeId : "dark";
  currentTheme = found;
  document.documentElement.setAttribute("data-theme", found);
  renderThemeGrid();
}

function applyCustomAppearance(background, accent) {
  customBackground = String(background || "").trim();
  customAccent = normalizeHex(accent);
  if (customBackground) {
    const url = pathToFileUrl(customBackground).replace(/"/g, "%22");
    document.documentElement.style.setProperty("--custom-bg-image", `url("${url}")`);
  } else {
    document.documentElement.style.removeProperty("--custom-bg-image");
  }
  if (customAccent) {
    document.documentElement.style.setProperty("--primary", customAccent);
  } else {
    document.documentElement.style.removeProperty("--primary");
  }
}

function renderThemeGrid() {
  if (!themeGrid) return;
  themeGrid.replaceChildren();
  const visible = THEMES.filter((theme) => themeFilter === "all" || theme.group === themeFilter);
  for (const theme of visible) {
    const card = document.createElement("button");
    card.type = "button";
    card.className = "theme-card" + (theme.id === currentTheme ? " active" : "");
    card.dataset.themeId = theme.id;
    const swatch = document.createElement("div");
    swatch.className = "theme-swatch";
    swatch.style.background = theme.bg;
    swatch.style.setProperty("--swatch-accent", theme.accent);
    card.appendChild(swatch);
    const meta = document.createElement("div");
    meta.className = "theme-meta";
    const name = document.createElement("span");
    name.className = "theme-name";
    name.textContent = theme.name;
    const tag = document.createElement("span");
    tag.className = "theme-tag";
    tag.textContent = theme.id === currentTheme ? "ACTIVE" : theme.group.toUpperCase();
    meta.append(name, tag);
    card.appendChild(meta);
    card.addEventListener("click", async () => {
      applyTheme(theme.id);
      const field = settingsFields.find((item) => item.key === "theme");
      if (field) field.value = theme.id;
      if (invoke) {
        try {
          await invoke("set_setting", { key: "theme", value: theme.id });
        } catch (err) {
          showToast(`Save failed: ${err}`);
          return;
        }
      }
      showToast(`Theme: ${theme.name}`);
    });
    themeGrid.appendChild(card);
  }
}

async function initTheme() {
  applyTheme(currentTheme);
  if (!invoke) return;
  try {
    const storedTheme = await invoke("get_setting", { key: "theme" });
    if (storedTheme) applyTheme(storedTheme);
    const background = await invoke("get_setting", { key: "custom_background_image" });
    const accent = await invoke("get_setting", { key: "custom_accent_color" });
    if (themeBackgroundInput) themeBackgroundInput.value = background || "";
    if (themeAccentInput && normalizeHex(accent)) themeAccentInput.value = accent;
    applyCustomAppearance(background || "", accent || "");
  } catch (err) {
    console.debug("theme load failed", err);
  }
}

function syncThemeFromFields() {
  const themeField = settingsFields.find((item) => item.key === "theme");
  if (themeField && themeField.value) applyTheme(themeField.value);
  const backgroundField = settingsFields.find((item) => item.key === "custom_background_image");
  const accentField = settingsFields.find((item) => item.key === "custom_accent_color");
  const background = backgroundField ? backgroundField.value || "" : "";
  const accent = accentField ? accentField.value || "" : "";
  if (themeBackgroundInput) themeBackgroundInput.value = background;
  if (themeAccentInput && normalizeHex(accent)) themeAccentInput.value = accent;
  applyCustomAppearance(background, accent);
}

async function handleThemeApply() {
  let background = themeBackgroundInput.value.trim();
  const accent = normalizeHex(themeAccentInput.value);
  if (invoke) {
    try {
      if (background) {
        background = await invoke("settings_set_custom_background", { path: background });
      } else {
        await invoke("set_setting", { key: "custom_background_image", value: "" });
      }
      await invoke("set_setting", { key: "custom_accent_color", value: accent });
      const backgroundField = settingsFields.find((item) => item.key === "custom_background_image");
      if (backgroundField) backgroundField.value = background;
      const accentField = settingsFields.find((item) => item.key === "custom_accent_color");
      if (accentField) accentField.value = accent;
      if (themeBackgroundInput) themeBackgroundInput.value = background;
    } catch (err) {
      showToast(`Save failed: ${err}`);
      return;
    }
  }
  applyCustomAppearance(background, accent);
  showToast("Appearance saved");
}

async function handleThemeClear() {
  if (themeBackgroundInput) themeBackgroundInput.value = "";
  if (themeAccentInput) themeAccentInput.value = "#4edea3";
  applyCustomAppearance("", "");
  if (invoke) {
    try {
      await invoke("settings_clear_custom_background");
      await invoke("set_setting", { key: "custom_accent_color", value: "" });
      const backgroundField = settingsFields.find((item) => item.key === "custom_background_image");
      if (backgroundField) backgroundField.value = "";
      const accentField = settingsFields.find((item) => item.key === "custom_accent_color");
      if (accentField) accentField.value = "";
    } catch (err) {
      showToast(`Save failed: ${err}`);
      return;
    }
  }
  showToast("Appearance cleared");
}

function formatLogTime(date) {
  return date.toTimeString().slice(0, 8);
}

function logLevelForLine(text) {
  const lower = String(text).toLowerCase();
  if (lower.includes("[error]") || lower.includes("error") || lower.includes("erro") || lower.includes("failed") || lower.includes("exception")) {
    return "error";
  }
  if (lower.includes("warn")) return "warn";
  if (lower.includes("debug") || lower.includes("debu")) return "debug";
  return "info";
}

function recordGlobalLog(line, source = "desktop") {
  const text = String(line ?? "");
  if (!text.trim()) return;
  globalLogs.push({
    time: formatLogTime(new Date()),
    level: logLevelForLine(text),
    source,
    line: text,
  });
  if (globalLogs.length > 2000) globalLogs.splice(0, globalLogs.length - 2000);
  renderHomeLiveLog();
  if (currentView === "logs") renderLogs();
}

function renderHomeLiveLog() {
  if (!homeLiveLog) return;
  if (!globalLogs.length) {
    homeLiveLog.textContent = "No activity yet.";
    return;
  }
  const recent = globalLogs.slice(-8);
  homeLiveLog.textContent = recent
    .map((entry) => `${entry.time} [${entry.level.toUpperCase()}] ${entry.line}`)
    .join("\n");
  homeLiveLog.scrollTop = homeLiveLog.scrollHeight;
}

function renderLogs() {
  if (!logList) return;
  const rows = globalLogs.filter((entry) => logFilter === "all" || entry.level === logFilter);
  logList.replaceChildren();
  if (!rows.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = logFilter === "all"
      ? "No log output yet."
      : `No ${logFilter.toUpperCase()} log entries.`;
    logList.appendChild(empty);
  } else {
    for (const entry of rows) {
      const row = document.createElement("div");
      row.className = "log-row";
      const time = document.createElement("span");
      time.className = "log-time";
      time.textContent = entry.time;
      const level = document.createElement("span");
      level.className = `log-level ${entry.level}`;
      level.textContent = entry.level === "debug" ? "DEBU" : entry.level === "error" ? "ERRO" : entry.level.toUpperCase();
      const message = document.createElement("span");
      message.className = "log-message";
      message.textContent = entry.line;
      row.append(time, level, message);
      logList.appendChild(row);
    }
    logList.scrollTop = logList.scrollHeight;
  }
  logCount.textContent = `${rows.length} entr${rows.length === 1 ? "y" : "ies"}`;
}

async function copyLogs() {
  const rows = globalLogs.filter((entry) => logFilter === "all" || entry.level === logFilter);
  const text = rows
    .map((entry) => `${entry.time} [${entry.level.toUpperCase()}] ${entry.line}`)
    .join("\n");
  try {
    await navigator.clipboard.writeText(text);
    showToast("Logs copied");
  } catch (err) {
    showToast(`Copy failed: ${err}`);
  }
}

function homeNameFromPath(path) {
  if (homeTargetApi) return homeTargetApi.nameFromOutsidePath(path);
  const cleaned = String(path || "").trim().replace(/[\\/]+$/, "");
  if (!cleaned) return "";
  const parts = cleaned.split(/[\\/]+/);
  return (parts[parts.length - 1] || "").trim();
}

function currentHomeOutsideGame() {
  if (homeTargetApi) {
    return homeTargetApi.buildOutsideTarget(
      homeOutsidePath ? homeOutsidePath.value : "",
      homeOutsideName ? homeOutsideName.value : "",
      homeOutsideAppId ? homeOutsideAppId.value : ""
    );
  }
  const path = homeOutsidePath ? homeOutsidePath.value.trim() : "";
  if (!path) return null;
  const rawId = homeOutsideAppId ? homeOutsideAppId.value.trim() : "";
  return {
    app_id: /^\d+$/.test(rawId) ? rawId : "0",
    name: (homeOutsideName ? homeOutsideName.value.trim() : "") || homeNameFromPath(path),
    path,
    installed: true,
    outside: true,
  };
}

function syncHomeOutsideTarget(fillName = false) {
  if (homeSourceMode !== "outside") return;
  if (fillName && homeOutsideName && !homeOutsideName.value.trim() && homeOutsidePath) {
    homeOutsideName.value = homeNameFromPath(homeOutsidePath.value);
  }
  homeSelectedGame = currentHomeOutsideGame();
  updateQuickstartTarget();
  updateHomeOnlineLabel();
  refreshHomeOnlineState();
}

function setHomeSourceMode(mode) {
  homeSourceMode = mode === "outside" ? "outside" : "steam";
  if (homeSourceSteam) homeSourceSteam.checked = homeSourceMode === "steam";
  if (homeSourceOutside) homeSourceOutside.checked = homeSourceMode === "outside";
  if (homeOutsideFields) homeOutsideFields.hidden = homeSourceMode !== "outside";
  if (homeSearchRow) homeSearchRow.hidden = homeSourceMode === "outside";
  if (homeGameList) homeGameList.hidden = homeSourceMode === "outside";
  if (homeSourceMode === "outside") {
    syncHomeOutsideTarget();
  } else {
    const selected = homeSteamSelectedGame;
    homeSelectedGame = selected
      ? games.find((game) => String(game.app_id) === String(selected.app_id)) || selected
      : null;
    updateQuickstartTarget();
    updateHomeOnlineLabel();
    refreshHomeOnlineState();
  }
  renderHomeGames();
  if (homeGameCount && homeSourceMode === "outside") homeGameCount.textContent = "Outside Steam";
}

function renderHomeGames() {
  if (!homeGameList) return;
  if (homeSourceMode !== "outside" && homeSelectedGame) {
    homeSelectedGame =
      games.find((game) => String(game.app_id) === String(homeSelectedGame.app_id)) || null;
  }
  updateQuickstartTarget();
  const query = (homeGameSearch && homeGameSearch.value.trim().toLowerCase()) || "";
  const filtered = games.filter((game) => {
    if (!query) return true;
    return String(game.name || "").toLowerCase().includes(query) || String(game.app_id).includes(query);
  });
  homeGameList.replaceChildren();
  if (!libraryReady && libraryStatus === "loading" && !games.length) {
    homeGameList.setAttribute("aria-busy", "true");
    homeGameCount.textContent = "Loading...";
    appendHomeSkeletons(2);
    return;
  }
  homeGameList.setAttribute("aria-busy", "false");
  const refreshing = libraryStatus === "refreshing" ? " · refreshing" : "";
  homeGameCount.textContent = `${filtered.length} game${filtered.length === 1 ? "" : "s"}${refreshing}`;
  if (!filtered.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = games.length
      ? "No games match your search."
      : libraryStatus === "error"
        ? "Library scan failed. Click Refresh to retry."
        : "No games found in your Steam libraries.";
    homeGameList.appendChild(empty);
    return;
  }
  for (const game of filtered.slice(0, 12)) {
    const row = document.createElement("div");
    row.className = "home-game-row";
    if (homeSelectedGame && String(homeSelectedGame.app_id) === String(game.app_id)) {
      row.classList.add("selected");
    }
    row.title = "Click to target this game for LumaCore and Online Fix actions";
    row.addEventListener("click", () => selectHomeGame(game));
    const main = document.createElement("div");
    main.className = "home-game-main";
    const name = document.createElement("span");
    name.className = "home-game-name";
    name.textContent = game.name || `App ${game.app_id}`;
    const id = document.createElement("span");
    id.className = "home-game-id";
    id.textContent = `App ID ${game.app_id}${game.installed ? " - installed" : ""}`;
    main.append(name, id);
    row.appendChild(main);
    const actions = document.createElement("div");
    actions.className = "home-game-actions";
    actions.appendChild(makeButton("Fix", "", () => openGameInFix(game)));
    actions.appendChild(makeButton("Downgrade", "", () => openGameInDowngrade(game)));
    row.appendChild(actions);
    homeGameList.appendChild(row);
  }
}

function selectHomeGame(game) {
  homeSteamSelectedGame = game;
  homeSelectedGame = game;
  renderHomeGames();
  updateHomeOnlineLabel();
  updateQuickstartTarget();
  refreshHomeOnlineState();
}

function updateQuickstartTarget() {
  if (!quickstartTarget) return;
  if (homeSourceMode !== "outside" && !libraryReady && libraryStatus === "loading" && !games.length) {
    quickstartTarget.textContent = "Loading games...";
    return;
  }
  if (homeSourceMode === "outside" && !homeSelectedGame) {
    quickstartTarget.textContent = "Choose a game folder";
    return;
  }
  quickstartTarget.textContent = homeSelectedGame
    ? homeSelectedGame.name || `App ${homeSelectedGame.app_id}`
    : "No game selected";
}

function updateHomeOnlineLabel(enabled) {
  if (!homeLcOnlineState) return;
  if (!homeSelectedGame) {
    homeLcOnlineState.textContent = "Select a target game";
    return;
  }
  const target = homeSelectedGame.name || `App ${homeSelectedGame.app_id}`;
  homeLcOnlineState.textContent =
    enabled === undefined
      ? `Target: ${target}`
      : `Target: ${target} - ${enabled ? "Online Fix ON" : "Online Fix OFF"}`;
}

async function refreshHomeOnlineState() {
  if (!homeSelectedGame || !/^\d+$/.test(String(homeSelectedGame.app_id)) || String(homeSelectedGame.app_id) === "0") {
    updateHomeOnlineLabel();
    return;
  }
  if (!invoke) return;
  const appId = String(homeSelectedGame.app_id);
  try {
    const enabled = await invoke("lumacore_online_fix_status", { appId });
    if (homeSelectedGame && String(homeSelectedGame.app_id) === appId) {
      updateHomeOnlineLabel(Boolean(enabled));
    }
  } catch (err) {
    console.debug("online fix status failed", err);
  }
}

function lumacoreIsInstalled() {
  return Boolean(
    lumacoreStatus && (lumacoreStatus.installed || lumacoreStatus.installed_version)
  );
}

function setupGateLocked() {
  if (!invoke) return false;
  if (appPlatform !== "windows") return false;
  if (!lumacoreStatus) return false;
  return !lumacoreIsInstalled();
}

function updateSetupGateVisibility() {
  const locked = setupGateLocked();
  const inlineViews = new Set(["add", "older", "fix"]);
  const banner = document.getElementById("setup-banner");
  if (banner) {
    banner.hidden = !locked || currentView === "home" || inlineViews.has(currentView);
  }
  document.querySelectorAll(".setup-gate").forEach((gate) => {
    gate.hidden = !locked || gate.dataset.setupView !== currentView;
  });
}

function applySetupGate() {
  const locked = setupGateLocked();
  setupReady = !locked;
  document.body.classList.toggle("setup-locked", locked);
  document.querySelectorAll("[data-requires-setup]").forEach((button) => {
    if (locked) {
      if (button.dataset.setupPrevDisabled === undefined) {
        button.dataset.setupPrevDisabled = button.disabled ? "1" : "0";
      }
      button.disabled = true;
      button.setAttribute("aria-disabled", "true");
      if (button.dataset.setupTitle === undefined) {
        button.dataset.setupTitle = button.title || "";
      }
      button.title = "Set up LumaCore on Home first";
    } else {
      if (button.dataset.setupPrevDisabled === "0") button.disabled = false;
      delete button.dataset.setupPrevDisabled;
      button.removeAttribute("aria-disabled");
      if (button.dataset.setupTitle !== undefined) {
        button.title = button.dataset.setupTitle;
        delete button.dataset.setupTitle;
      }
    }
  });
  updateSetupGateVisibility();
}

function requireSetupReady() {
  if (setupReady) return true;
  showToast("Finish LumaCore setup on Home first");
  switchView("home");
  return false;
}

function renderLumacoreStatus(status) {
  if (!homeLcStatus) return;
  const data = status || {};
  const installed = Boolean(data.installed || data.installed_version);
  const hasUpdate = Boolean(installed && data.update_available && data.latest_version);
  const setupStrong = homeLcSetup ? homeLcSetup.querySelector("strong") : null;
  const setupDesc = homeLcSetup ? homeLcSetup.querySelector("span") : null;
  if (setupStrong && setupDesc) {
    if (!installed) {
      setupStrong.textContent = "Auto LC Setup";
      setupDesc.textContent = "One-click full setup";
      if (homeLcSetup) {
        homeLcSetup.disabled = false;
        homeLcSetup.classList.add("primary");
        homeLcSetup.title = "";
      }
    } else if (hasUpdate) {
      setupStrong.textContent = "Update LumaCore";
      setupDesc.textContent = `Optional update ${data.installed_version} -> ${data.latest_version}`;
      if (homeLcSetup) {
        homeLcSetup.disabled = false;
        homeLcSetup.classList.add("primary");
        homeLcSetup.title = `Optional LumaCore update to ${data.latest_version}`;
      }
    } else {
      setupStrong.textContent = "LumaCore Installed";
      setupDesc.textContent = `${data.installed_version} is active`;
      if (homeLcSetup) {
        homeLcSetup.disabled = true;
        homeLcSetup.classList.remove("primary");
        homeLcSetup.title = "LumaCore is installed and up to date";
      }
    }
  }
  if (data.installed_version) {
    homeLcStatus.textContent = hasUpdate
      ? `${data.installed_version} -> ${data.latest_version}`
      : `${data.installed_version} Ready`;
    homeLcStatus.title = `Installed ${data.installed_version}${data.latest_version ? ` - latest ${data.latest_version}` : ""}`;
  } else {
    homeLcStatus.textContent = data.latest_version ? `Not installed - latest ${data.latest_version}` : "Not installed";
    homeLcStatus.title = "LumaCore is not installed in the Steam folder";
  }
}

async function loadLumacoreStatus(force = false) {
  if (!homeLcStatus) return;
  if (!invoke) {
    homeLcStatus.textContent = "Unavailable";
    return;
  }
  try {
    lumacoreStatus = await invoke("lumacore_status", { force });
    renderLumacoreStatus(lumacoreStatus);
    applySetupGate();
    await loadLumacoreStatusBanner();
  } catch (err) {
    homeLcStatus.textContent = "Status failed";
    if (lumacoreWarningBanner) lumacoreWarningBanner.hidden = true;
    console.debug("lumacore status failed", err);
  }
}

function appendLumacoreLog(line) {
  recordGlobalLog(String(line ?? ""), "lumacore");
}

function appendSteamDowngradeLog(line) {
  const text = String(line ?? "");
  recordGlobalLog(text, "steam");
  if (!steamDowngradeLog) return;
  if (!steamDowngradeLog.dataset.started) {
    steamDowngradeLog.textContent = "";
    steamDowngradeLog.dataset.started = "1";
  }
  if (steamDowngradeLogDetails) steamDowngradeLogDetails.open = true;
  const next = steamDowngradeLog.textContent ? `${steamDowngradeLog.textContent}\n${text}` : text;
  steamDowngradeLog.textContent = next;
}

function formatSteamVersionDate(raw) {
  const text = String(raw || "");
  if (!/^\d{14}$/.test(text)) return text;
  return `${text.slice(0, 4)}-${text.slice(4, 6)}-${text.slice(6, 8)} ${text.slice(8, 10)}:${text.slice(10, 12)}`;
}

async function loadLumacoreStatusBanner() {
  if (!lumacoreWarningBanner) return;
  if (!invoke || appPlatform !== "windows") {
    lumacoreWarningBanner.hidden = true;
    return;
  }
  try {
    const message = await invoke("lumacore_status_banner");
    if (message) {
      lumacoreWarningText.textContent = message;
      lumacoreWarningBanner.hidden = false;
    } else {
      lumacoreWarningBanner.hidden = true;
    }
  } catch (err) {
    console.debug("lumacore status banner failed", err);
    lumacoreWarningBanner.hidden = true;
  }
}

function updateSteamDowngradeBusy() {
  if (steamDowngradeApply) {
    steamDowngradeApply.disabled = steamDowngradeBusy || !steamDowngradeSelect?.value;
  }
  if (steamDowngradeRefresh) steamDowngradeRefresh.disabled = steamDowngradeBusy;
  if (steamDowngradeRestore) steamDowngradeRestore.disabled = steamDowngradeBusy;
}

function renderSteamDowngradeStatus(status) {
  const data = status || {};
  steamDowngradeVersions = Array.isArray(data.versions) ? data.versions : [];
  const currentBuild = data.current_build || "";
  if (steamDowngradeState) {
    steamDowngradeState.textContent = data.update_blocked
      ? "Updates blocked"
      : currentBuild
        ? `Build ${currentBuild}`
        : "Ready";
  }
  if (steamDowngradeSummary) {
    steamDowngradeSummary.textContent = `${
      currentBuild ? `Current Steam build: ${currentBuild}` : "Current Steam build not detected"
    } · ${data.update_blocked ? "automatic updates blocked" : "automatic updates allowed"}`;
  }
  if (steamDowngradeSelect) {
    const previous = steamDowngradeSelect.value;
    steamDowngradeSelect.replaceChildren();
    const placeholder = document.createElement("option");
    placeholder.value = "";
    placeholder.textContent = "Select a Steam version";
    steamDowngradeSelect.appendChild(placeholder);
    for (const version of steamDowngradeVersions) {
      const option = document.createElement("option");
      option.value = version.date;
      option.textContent = `${formatSteamVersionDate(version.date)} - build ${version.manifest}${
        version.notes ? ` - ${version.notes}` : ""
      }`;
      steamDowngradeSelect.appendChild(option);
    }
    const currentIndex = steamDowngradeVersions.findIndex(
      (version) => version.manifest === currentBuild || version.date === currentBuild
    );
    let pick = "";
    if (previous && steamDowngradeVersions.some((version) => version.date === previous)) {
      pick = previous;
    } else if (currentIndex >= 0) {
      const older = steamDowngradeVersions[currentIndex + 1] || steamDowngradeVersions[currentIndex];
      pick = older.date;
    } else if (steamDowngradeVersions.length > 0) {
      pick = steamDowngradeVersions[0].date;
    }
    steamDowngradeSelect.value = pick;
  }
  updateSteamDowngradeBusy();
}

async function loadSteamDowngradeStatus(force = false) {
  if (!invoke || appPlatform !== "windows" || !steamDowngradeCard) return;
  try {
    const status = await invoke("steam_downgrade_status", { force });
    steamDowngradeLoaded = true;
    renderSteamDowngradeStatus(status);
    if (force) {
      appendSteamDowngradeLog(
        `Loaded ${status.versions.length} Steam versions (${status.cached ? "cache" : "online"}).`
      );
    }
  } catch (err) {
    if (steamDowngradeState) steamDowngradeState.textContent = "Unavailable";
    if (steamDowngradeSummary) {
      steamDowngradeSummary.textContent = `Could not load Steam versions: ${err}`;
    }
    if (force) appendSteamDowngradeLog(`[error] ${err}`);
  }
}

async function handleSteamDowngradeApply() {
  if (!invoke || steamDowngradeBusy) return;
  const date = steamDowngradeSelect?.value || "";
  if (!date) {
    showToast("Select a Steam version first");
    return;
  }
  const version = steamDowngradeVersions.find((item) => item.date === date);
  const label = version
    ? `${formatSteamVersionDate(date)} (build ${version.manifest})`
    : date;
  if (
    !window.confirm(
      `Downgrade Steam to ${label}? Steam will close, update to that build, and reopen. Existing games and saves are not affected.`
    )
  ) {
    return;
  }
  steamDowngradeBusy = true;
  updateSteamDowngradeBusy();
  appendSteamDowngradeLog(`[steam] Starting downgrade to ${label}...`);
  try {
    const result = await invoke("steam_downgrade_apply", { date });
    appendSteamDowngradeLog(`[steam] ${result.message}`);
    showToast(result.message);
  } catch (err) {
    appendSteamDowngradeLog(`[error] ${err}`);
    showToast(`Steam downgrade failed: ${err}`);
  } finally {
    steamDowngradeBusy = false;
    updateSteamDowngradeBusy();
    await loadSteamDowngradeStatus(false);
  }
}

async function handleSteamDowngradeRestore() {
  if (!invoke || steamDowngradeBusy) return;
  if (
    !window.confirm(
      "Remove the Steam update block and let Steam update back to the latest client? Steam will close and reopen."
    )
  ) {
    return;
  }
  steamDowngradeBusy = true;
  updateSteamDowngradeBusy();
  appendSteamDowngradeLog("[steam] Restoring automatic Steam updates...");
  try {
    const result = await invoke("steam_downgrade_restore");
    appendSteamDowngradeLog(`[steam] ${result.message}`);
    showToast(result.message);
  } catch (err) {
    appendSteamDowngradeLog(`[error] ${err}`);
    showToast(`Restore updates failed: ${err}`);
  } finally {
    steamDowngradeBusy = false;
    updateSteamDowngradeBusy();
    await loadSteamDowngradeStatus(false);
  }
}

async function handleLcSetup() {
  if (!invoke || lumacoreBusy) return;
  lumacoreBusy = true;
  homeLcSetup.disabled = true;
  homeLcStatus.textContent = "Installing...";
  const variant = homeLcVariant ? homeLcVariant.value : "release";
  appendLumacoreLog(`[lumacore] Starting Auto LC Setup (${variant})`);
  try {
    const result = await invoke("lumacore_install", { variant });
    appendLumacoreLog(`[lumacore] ${result.message}`);
    showToast(result.message);
    await loadLumacoreStatus(true);
  } catch (err) {
    appendLumacoreLog(`[lumacore] Setup failed: ${err}`);
    showToast(`LumaCore setup failed: ${err}`);
    homeLcStatus.textContent = "Setup failed";
  } finally {
    lumacoreBusy = false;
    renderLumacoreStatus(lumacoreStatus);
  }
}

async function handleLcDeactivate() {
  if (!invoke || lumacoreBusy) return;
  if (!window.confirm("Deactivate LumaCore and remove its DLLs from the Steam folder?")) return;
  lumacoreBusy = true;
  homeLcDeactivate.disabled = true;
  appendLumacoreLog("[lumacore] Deactivating LumaCore");
  try {
    const result = await invoke("lumacore_deactivate");
    appendLumacoreLog(`[lumacore] ${result.message}`);
    showToast(result.message);
    await loadLumacoreStatus(true);
  } catch (err) {
    appendLumacoreLog(`[lumacore] Deactivate failed: ${err}`);
    showToast(`Deactivate failed: ${err}`);
  } finally {
    lumacoreBusy = false;
    homeLcDeactivate.disabled = false;
  }
}

async function handleLcOnlineFix() {
  if (!invoke || lumacoreBusy) return;
  if (!requireSetupReady()) return;
  if (!homeSelectedGame) {
    showToast("Select a target game first");
    return;
  }
  const appId = String(homeSelectedGame.app_id);
  if (!/^\d+$/.test(appId) || appId === "0") {
    showToast("Enter a numeric App ID for LC Online Fix");
    return;
  }
  lumacoreBusy = true;
  homeLcOnline.disabled = true;
  appendLumacoreLog(`[lumacore] Toggling LC Online Fix for App ${appId}`);
  try {
    const result = await invoke("lumacore_toggle_online_fix", { appId });
    appendLumacoreLog(`[lumacore] ${result.message}`);
    showToast(result.message);
    updateHomeOnlineLabel(Boolean(result.enabled));
  } catch (err) {
    appendLumacoreLog(`[lumacore] Online Fix failed: ${err}`);
    showToast(`Online Fix failed: ${err}`);
  } finally {
    lumacoreBusy = false;
    homeLcOnline.disabled = false;
  }
}

async function handleLcMultiplayer() {
  if (!requireSetupReady()) return;
  if (!homeSelectedGame) {
    showToast("Select a target game first");
    return;
  }
  openGameInFix(homeSelectedGame);
  await handleMultiplayerFix();
}

async function initLumacoreEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("lumacore-log", (event) => {
    appendLumacoreLog(event.payload);
  });
  await window.__TAURI__.event.listen("steam-downgrade-log", (event) => {
    appendSteamDowngradeLog(event.payload);
  });
}

function fixEmuModeValue() {
  const checked = fixEmuRadios.find((radio) => radio.checked);
  return checked ? checked.value : "regular";
}

function setFixEmuMode(mode) {
  const wanted = mode || "regular";
  let matched = false;
  for (const radio of fixEmuRadios) {
    radio.checked = radio.value === wanted;
    if (radio.checked) matched = true;
  }
  if (!matched && fixEmuRadios[0]) fixEmuRadios[0].checked = true;
  updateFixEmuFields();
}

function updateFixEmuFields() {
  const advanced = fixEmuModeValue() === "coldclient_advanced";
  if (fixGsePanel) fixGsePanel.hidden = !advanced;
  updateFixGseFields();
}

function requireQuickGame(requireFolder = false) {
  if (!homeSelectedGame) {
    showToast("Select a target game first");
    return null;
  }
  if (requireFolder && !homeSelectedGame.path) {
    showToast("Selected game has no install folder");
    return null;
  }
  return homeSelectedGame;
}

async function handleQuickGoldberg() {
  const game = requireQuickGame(true);
  if (!game) return;
  if (!requireSetupReady()) return;
  if (
    !window.confirm(
      `Apply Goldberg Emu to ${game.name || `App ${game.app_id}`}?\n\n` +
        "This replaces the Steam API files and breaks Steam achievements and cloud saves.\n\n" +
        "Prefer Remove SteamStub DRM for Steam-DRM games. Continue?"
    )
  ) {
    return;
  }
  openGameInFix(game);
  setFixEmuMode("regular");
  await handleFixSubmit();
}

async function handleQuickSteamStub() {
  const game = requireQuickGame(true);
  if (!game) return;
  if (!requireSetupReady()) return;
  openGameInFix(game);
  await handleSteamStubUnpack();
}

async function handleQuickSteamAuto() {
  const game = requireQuickGame(true);
  if (!game) return;
  if (!requireSetupReady()) return;
  const mode = await chooseSteamautoMode();
  if (!mode) return;
  openGameInFix(game);
  fixSteamautoMode.value = mode;
  await handleSteamAuto();
}

async function handleQuickDlcCheck() {
  const game = requireQuickGame(false);
  if (!game) return;
  if (!/^\d+$/.test(String(game.app_id)) || String(game.app_id) === "0") {
    showToast("Enter a numeric App ID for DLC Check");
    return;
  }
  openGameInFix(game);
  await handleCheckDlc();
}

async function handleQuickLetUpdates() {
  if (!requireSetupReady()) return;
  await openLetUpdatesModal(homeSelectedGame ? homeSelectedGame.name || "" : "");
}

async function handleQuickCrackFiles() {
  const game = requireQuickGame(true);
  if (!game) return;
  if (!requireSetupReady()) return;
  if (!invoke) {
    showToast("Tauri runtime unavailable");
    return;
  }
  let candidates = [];
  try {
    candidates = await invoke("crack_fix_candidates", {
      gameName: game.name || `App ${game.app_id}`,
    });
  } catch (err) {
    showToast(`Crack Files search failed: ${err}`);
    return;
  }
  if (!candidates.length) {
    showToast(`No Crack Files entry found for ${game.name || `App ${game.app_id}`}`);
    return;
  }
  const candidate = candidates.length === 1 ? candidates[0] : await chooseCrackCandidate(candidates, game);
  if (!candidate) return;
  openGameInFix(game);
  fixCrackGameIndex.value = String(candidate.game_index ?? 0);
  fixCrackFixIndex.value = String(candidate.fix_index ?? 0);
  await handleCrackFix();
}

function chooseCrackCandidate(candidates, game) {
  return new Promise((resolve) => {
    crackCandidateResolve = resolve;
    crackFilesSubtitle.textContent = `${candidates.length} matching entries for ${game.name || `App ${game.app_id}`}.`;
    crackFilesList.replaceChildren();
    for (const candidate of candidates) {
      const row = document.createElement("div");
      row.className = "lu-row cf-row";
      const info = document.createElement("div");
      info.className = "cf-info";
      const name = document.createElement("span");
      name.className = "lu-name";
      name.textContent = candidate.name || "Crack Files entry";
      const meta = document.createElement("span");
      meta.className = "cf-meta";
      meta.textContent = [
        candidate.build_id ? `Build ${candidate.build_id}` : "",
        candidate.fix_filename || "",
      ]
        .filter(Boolean)
        .join(" · ");
      info.append(name, meta);
      const apply = document.createElement("button");
      apply.type = "button";
      apply.className = "primary";
      apply.textContent = "Apply";
      apply.addEventListener("click", () => closeCrackCandidateModal(candidate));
      row.append(info, apply);
      crackFilesList.appendChild(row);
    }
    crackFilesModal.hidden = false;
  });
}

function closeCrackCandidateModal(candidate) {
  crackFilesModal.hidden = true;
  const resolve = crackCandidateResolve;
  crackCandidateResolve = null;
  if (resolve) resolve(candidate);
}

function chooseSteamautoMode() {
  return new Promise((resolve) => {
    steamautoQuickResolve = resolve;
    steamautoQuickModal.hidden = false;
    steamautoQuickFull.focus();
  });
}

function closeSteamautoModal(mode) {
  steamautoQuickModal.hidden = true;
  const resolve = steamautoQuickResolve;
  steamautoQuickResolve = null;
  if (resolve) resolve(mode);
}

function letUpdatesFilteredGames() {
  const query = (luSearch.value || "").trim().toLowerCase();
  return letUpdatesGames.filter((game) => {
    if (!query) return true;
    return `${game.name || ""} ${game.app_id || ""}`.toLowerCase().includes(query);
  });
}

function renderLetUpdatesHelperStatus() {
  luHelperStatus.textContent = letUpdatesHelperExists
    ? "Helper status: installed (00_LetUpdate_override.lua)"
    : "Helper status: not installed";
  luHelperAdd.disabled = letUpdatesHelperExists;
  luHelperRemove.disabled = !letUpdatesHelperExists;
}

function updateLetUpdatesSummary() {
  const boxes = [...luGameList.querySelectorAll('input[type="checkbox"]')];
  const checked = boxes.filter((box) => box.checked).length;
  if (boxes.length) {
    luCount.textContent = `${checked} / ${boxes.length} selected`;
  } else {
    luCount.textContent = letUpdatesGames.length
      ? "No games match your search"
      : "No pinned games found";
  }
  luToggleAll.disabled = boxes.length === 0;
  luToggleAll.textContent = boxes.length && checked === boxes.length ? "Deselect All" : "Select All";
}

function renderLetUpdatesGames() {
  luGameList.replaceChildren();
  const filtered = letUpdatesFilteredGames();
  if (!filtered.length) {
    const empty = document.createElement("span");
    empty.className = "empty-inline";
    empty.textContent = letUpdatesGames.length
      ? "No games match your search."
      : "No pinned stplug-in Lua games found.";
    luGameList.appendChild(empty);
    updateLetUpdatesSummary();
    return;
  }
  for (const game of filtered) {
    const row = document.createElement("label");
    row.className = "lu-row";
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = Boolean(game.allow_update);
    box.dataset.appid = game.app_id;
    const name = document.createElement("span");
    name.className = "lu-name";
    name.textContent = game.name || `App ${game.app_id}`;
    const id = document.createElement("span");
    id.className = "lu-id";
    id.textContent = `App ${game.app_id}`;
    const state = document.createElement("span");
    state.className = "lu-state";
    state.textContent = box.checked ? "updates on" : "pinned";
    box.addEventListener("change", () => {
      game.allow_update = box.checked;
      state.textContent = box.checked ? "updates on" : "pinned";
      updateLetUpdatesSummary();
    });
    row.append(box, name, id, state);
    luGameList.appendChild(row);
  }
  updateLetUpdatesSummary();
}

async function openLetUpdatesModal(prefill = "") {
  luSearch.value = prefill;
  luCount.textContent = "Loading...";
  luHelperStatus.textContent = "Helper status: checking...";
  luGameList.replaceChildren();
  const loading = document.createElement("span");
  loading.className = "empty-inline";
  loading.textContent = "Loading games...";
  luGameList.appendChild(loading);
  letUpdatesModal.hidden = false;
  luSearch.focus();
  if (!invoke) {
    luCount.textContent = "Tauri runtime unavailable";
    return;
  }
  try {
    const data = await invoke("let_updates_games");
    letUpdatesGames = data.games || [];
    letUpdatesHelperExists = Boolean(data.helper_exists);
    renderLetUpdatesHelperStatus();
    renderLetUpdatesGames();
  } catch (err) {
    luCount.textContent = "Load failed";
    luGameList.replaceChildren();
    const error = document.createElement("span");
    error.className = "empty-inline";
    error.textContent = `Could not load pinned games: ${err}`;
    luGameList.appendChild(error);
    showToast(`LetUpdate list failed: ${err}`);
  }
}

function closeLetUpdatesModal() {
  letUpdatesModal.hidden = true;
}

async function handleLetUpdatesHelper(enabled) {
  if (!invoke) return;
  luHelperAdd.disabled = true;
  luHelperRemove.disabled = true;
  try {
    const result = await invoke("let_updates_helper", { enabled });
    letUpdatesHelperExists = Boolean(result.helper_exists);
    renderLetUpdatesHelperStatus();
    showToast(result.message);
  } catch (err) {
    renderLetUpdatesHelperStatus();
    showToast(`LetUpdate helper failed: ${err}`);
  }
}

async function handleLetUpdatesSave() {
  if (!invoke) return;
  const selected = letUpdatesGames
    .filter((game) => game.allow_update)
    .map((game) => game.app_id)
    .filter(Boolean);
  luSave.disabled = true;
  try {
    const result = await invoke("let_updates_apply", { allowUpdates: selected });
    if (!result.ok) {
      const detail = result.errors && result.errors.length ? result.errors[0] : "Could not update Lua manifest pins.";
      showToast(detail);
      return;
    }
    letUpdatesGames = result.games || [];
    letUpdatesHelperExists = Boolean(result.helper_exists);
    closeLetUpdatesModal();
    const suffix = result.global_override ? " Global override updated too." : "";
    showToast(`Updated ${result.changed_games || 0} game Lua file(s).${suffix}`);
  } catch (err) {
    showToast(`LetUpdate apply failed: ${err}`);
  } finally {
    luSave.disabled = false;
  }
}

function openGameInFix(game) {
  switchView("fix");
  populateFixGames();
  fixAppId.value = String(game.app_id);
  fixGameName.value = game.name || "";
  fixGameDir.value = game.path || "";
  const option = [...fixGameSelect.options].find((item) => item.value === String(game.app_id));
  if (option) fixGameSelect.value = option.value;
}

function openGameInDowngrade(game) {
  switchView("older");
  populateOlderGames();
  olderAppId.value = String(game.app_id);
  olderGameName.value = game.name || "";
  olderLibraryPath.value = libraryPathFromGameDir(game.path || "");
  const option = [...olderGameSelect.options].find((item) => item.value === String(game.app_id));
  if (option) olderGameSelect.value = option.value;
}

function refreshHomeStats() {
  if (!homeStatGames) return;
  if (!libraryReady && !games.length) {
    homeStatGames.textContent = "—";
    homeStatGamesDetail.textContent =
      libraryStatus === "error" ? "Scan failed" : "Loading...";
  } else {
    const installed = games.filter((game) => game.installed).length;
    homeStatGames.textContent = String(games.length);
    homeStatGamesDetail.textContent = `${installed} installed${
      libraryStatus === "refreshing"
        ? " · refreshing"
        : libraryStatus === "error"
          ? " · refresh failed"
          : ""
    }`;
  }
  homeStatVersion.textContent = versionEl.textContent || "desktop";
  renderHomeGames();
}

async function refreshHome() {
  if (!homeStatGames) return;
  refreshHomeStats();
  updateHomeOnlineLabel();
  refreshHomeOnlineState();
  renderHomeLiveLog();
  if (!queueStatLoaded) {
    homeStatQueue.textContent = "—";
    homeStatQueueDetail.textContent = "Checking...";
  }
  if (!invoke) return;
  try {
    queueView = await invoke("queue_state");
    queueStatLoaded = true;
    const active = queueView.items.filter((item) => item.state === "downloading" || item.state === "queued").length;
    const downloading = queueView.items.filter((item) => item.state === "downloading").length;
    homeStatQueue.textContent = String(active);
    homeStatQueueDetail.textContent = active
      ? `${downloading} downloading${queueView.paused ? " - paused" : ""}`
      : "Idle";
  } catch (err) {
    if (!queueStatLoaded) {
      homeStatQueue.textContent = "—";
      homeStatQueueDetail.textContent = "Unavailable";
    }
    console.debug("home queue load failed", err);
  }
}

function settingTabFor(field) {
  const key = String(field.key || "").toLowerCase();
  if (key === "theme" || key === "custom_background_image" || key === "custom_accent_color") return "theme";
  if (field.secret || /path|key|dir|rclone|drive|proxy|cookie|hubcap|morrenus|ryuu|depotbox|manifesthub|steam_web|gdrive|webui_custom/.test(key)) return "paths";
  if (/download|queue|backup|cloud|provider|parallel|concurrency|speed|retention|watcher|preserve|mute|notifications|tray|auto_update_defaults|use_smoke|dlc_unlocker|close_to_tray|auto_update_check|update_interval|global_update/.test(key)) return "downloads";
  return "preferences";
}

function renderSettingsPanels() {
  const generalTabs = ["preferences", "paths", "downloads"];
  settingsPanelTheme.hidden = currentSettingsTab !== "theme";
  settingsPanelGeneral.hidden = !generalTabs.includes(currentSettingsTab);
  settingsPanelAbout.hidden = currentSettingsTab !== "updates";
  if (gbeIdentityPanel) gbeIdentityPanel.hidden = currentSettingsTab !== "paths";
  if (providerKeysPanel) providerKeysPanel.hidden = currentSettingsTab !== "paths";
  const legacyImportPanel = document.getElementById("legacy-import-panel");
  if (legacyImportPanel) legacyImportPanel.hidden = currentSettingsTab !== "paths";
  settingsTabs.querySelectorAll(".settings-tab").forEach((tab) => {
    tab.classList.toggle("active", tab.dataset.settingsTab === currentSettingsTab);
  });
}

async function handleSettingsExport() {
  if (!invoke) return;
  const path = settingsExportPath.value.trim();
  settingsExport.disabled = true;
  try {
    const result = await invoke("settings_export", {
      path: path || null,
      includeSensitive: false,
    });
    settingsTransferStatus.textContent = result.message;
    showToast(result.message);
  } catch (err) {
    settingsTransferStatus.textContent = `Export failed: ${err}`;
    showToast(`Export failed: ${err}`);
  } finally {
    settingsExport.disabled = false;
  }
}

async function handleSettingsImport() {
  if (!invoke) return;
  const path = settingsImportPath.value.trim();
  if (!path) {
    showToast("Enter the settings JSON path to import");
    return;
  }
  settingsImport.disabled = true;
  try {
    const result = await invoke("settings_import", { path });
    settingsTransferStatus.textContent = result.message;
    showToast(result.message);
    await loadSettings();
  } catch (err) {
    settingsTransferStatus.textContent = `Import failed: ${err}`;
    showToast(`Import failed: ${err}`);
  } finally {
    settingsImport.disabled = false;
  }
}

async function handleSettingsKeyTest(premium) {
  if (!invoke) return;
  const button = premium ? settingsTestRyuuApi : settingsTestRyuu;
  button.disabled = true;
  settingsKeyStatus.textContent = premium ? "Testing Ryuu API key..." : "Testing Ryuu key...";
  try {
    const result = await invoke("settings_test_ryuu_key", { premium });
    settingsKeyStatus.textContent = result.message;
    showToast(result.message);
  } catch (err) {
    settingsKeyStatus.textContent = `Key test failed: ${err}`;
    showToast(`Key test failed: ${err}`);
  } finally {
    button.disabled = false;
  }
}

async function refreshRyuuSessionStatus() {
  if (!invoke) return;
  try {
    const status = await invoke("ryuu_session_status");
    if (providerRyuuSessionStatus) {
      providerRyuuSessionStatus.textContent = status.logged_in
        ? "Logged in (session saved)."
        : "Not logged in.";
    }
    if (providerRyuuDiscordLogout) {
      providerRyuuDiscordLogout.disabled = !status.logged_in;
    }
  } catch (err) {
    if (providerRyuuSessionStatus) {
      providerRyuuSessionStatus.textContent = `Status failed: ${err}`;
    }
  }
}

async function handleRyuuDiscordLogin() {
  if (!invoke) return;
  if (providerRyuuDiscordLogin) providerRyuuDiscordLogin.disabled = true;
  if (providerKeysStatus) {
    providerKeysStatus.textContent = "Complete the Discord login in the opened window...";
  }
  try {
    await invoke("ryuu_discord_login");
  } catch (err) {
    if (providerKeysStatus) providerKeysStatus.textContent = `Ryuu login failed: ${err}`;
    showToast(`Ryuu login failed: ${err}`);
  } finally {
    if (providerRyuuDiscordLogin) providerRyuuDiscordLogin.disabled = false;
  }
}

async function handleRyuuDiscordLogout() {
  if (!invoke) return;
  if (providerRyuuDiscordLogout) providerRyuuDiscordLogout.disabled = true;
  try {
    await invoke("ryuu_discord_logout");
    if (providerKeysStatus) providerKeysStatus.textContent = "Ryuu Discord session cleared.";
    showToast("Ryuu Discord session cleared");
    await refreshRyuuSessionStatus();
  } catch (err) {
    if (providerKeysStatus) providerKeysStatus.textContent = `Ryuu logout failed: ${err}`;
    showToast(`Ryuu logout failed: ${err}`);
    await refreshRyuuSessionStatus();
  }
}

function syncAutoBackupFields() {
  const provider = autobackupProvider.value;
  autobackupDest.disabled = provider !== "local";
  autobackupRemote.disabled = provider !== "rclone";
  autobackupLoadRemotes.disabled = provider !== "rclone";
}

async function loadAutoBackupSettings() {
  if (!invoke) return;
  try {
    const settings = await invoke("cloud_auto_backup_settings");
    autobackupInterval.value = String(settings.interval_minutes ?? 10);
    const config = settings.config || {};
    autobackupProvider.value = config.provider || "local";
    autobackupDest.value = config.dest_path || "";
    autobackupRemote.value = config.remote_dest || "";
    syncAutoBackupFields();
    autobackupStatus.textContent = `Auto backup: every ${settings.interval_minutes} min via ${autobackupProvider.value}`;
  } catch (err) {
    autobackupStatus.textContent = `Auto backup settings failed: ${err}`;
  }
}

async function handleAutoBackupSave() {
  if (!invoke) return;
  const intervalMinutes = Math.max(0, Number(autobackupInterval.value || 0));
  const config = {
    provider: autobackupProvider.value,
    dest_path: autobackupDest.value.trim(),
    remote_dest: autobackupRemote.value.trim(),
    rclone_exe: "",
  };
  autobackupSave.disabled = true;
  try {
    const saved = await invoke("cloud_save_auto_backup", { intervalMinutes, config });
    autobackupStatus.textContent = `Auto backup saved: every ${saved.interval_minutes} min via ${saved.config.provider}`;
    showToast("Auto backup settings saved");
  } catch (err) {
    autobackupStatus.textContent = `Save failed: ${err}`;
    showToast(`Auto backup save failed: ${err}`);
  } finally {
    autobackupSave.disabled = false;
  }
}

async function handleAutoBackupRun() {
  if (!invoke) return;
  autobackupRun.disabled = true;
  autobackupStatus.textContent = "Running auto backup...";
  try {
    const result = await invoke("cloud_run_auto_backup");
    autobackupStatus.textContent = result.message;
    recordGlobalLog(`[auto-backup] ${result.message}`, "cloud-saves");
    showToast(result.message);
  } catch (err) {
    autobackupStatus.textContent = `Auto backup failed: ${err}`;
    showToast(`Auto backup failed: ${err}`);
  } finally {
    autobackupRun.disabled = false;
  }
}

async function handleAutoBackupLoadRemotes() {
  if (!invoke) return;
  try {
    const result = await invoke("cloud_rclone_list_remotes", { rcloneExe: null });
    autobackupRcloneRemotes.replaceChildren();
    if (!result.ok) {
      autobackupStatus.textContent = `rclone: ${result.error || "list failed"}`;
      return;
    }
    for (const remote of result.remotes || []) {
      const option = document.createElement("option");
      option.value = `${remote}SteaMidraBackups`;
      option.label = remote;
      autobackupRcloneRemotes.appendChild(option);
    }
    autobackupStatus.textContent = `rclone: ${(result.remotes || []).length} remote(s) found`;
  } catch (err) {
    autobackupStatus.textContent = `rclone list failed: ${err}`;
  }
}

const PROVIDER_KEY_ROWS = [
  ["provider-hubcap-key", "morrenus_key", "Hubcap API key"],
  ["provider-ryuu-key", "ryuu_key", "Ryuu reseller key"],
  ["provider-ryuu-api-key", "ryuu_api_key", "Ryuu premium API key"],
  ["provider-depotbox-key", "depotbox_key", "DepotBox API key"],
  ["provider-steam-web-api-key", "steam_web_api_key", "Steam Web API key"],
  ["provider-manifesthub-key", "manifesthub_api_key", "ManifestHub API key"],
];

function fillProviderKeyInputs() {
  for (const [inputId, key] of PROVIDER_KEY_ROWS) {
    const input = document.getElementById(inputId);
    if (!input) continue;
    const field = settingsFields.find((item) => item.key === key);
    input.value = "";
    input.placeholder =
      field && field.value === "[ENCRYPTED]"
        ? "Saved (encrypted) - type to replace"
        : field && field.label
          ? field.label
          : "Enter key";
  }
}

async function saveProviderKey(inputId, key, label) {
  if (!invoke) return;
  const input = document.getElementById(inputId);
  const value = input ? input.value.trim() : "";
  if (!value) {
    showToast(`Enter a value for ${label}`);
    return;
  }
  try {
    await invoke("set_setting", { key, value });
    const field = settingsFields.find((item) => item.key === key);
    if (field) field.value = "[ENCRYPTED]";
    if (input) {
      input.value = "";
      input.placeholder = "Saved (encrypted) - type to replace";
    }
    if (providerKeysStatus) providerKeysStatus.textContent = `${label} saved.`;
    showToast(`${label} saved`);
  } catch (err) {
    showToast(`Save failed: ${err}`);
  }
}

async function runProviderKeyTest(premium) {
  if (!invoke) return;
  const button = document.getElementById(premium ? "provider-ryuu-api-test" : "provider-ryuu-test");
  if (button) button.disabled = true;
  if (providerKeysStatus) {
    providerKeysStatus.textContent = premium ? "Testing Ryuu API key..." : "Testing Ryuu reseller key...";
  }
  try {
    const result = await invoke("settings_test_ryuu_key", { premium });
    if (providerKeysStatus) providerKeysStatus.textContent = result.message;
    showToast(result.message);
  } catch (err) {
    if (providerKeysStatus) providerKeysStatus.textContent = `Key test failed: ${err}`;
    showToast(`Key test failed: ${err}`);
  } finally {
    if (button) button.disabled = false;
  }
}

function showAvatarPreview(dataUrl) {
  if (!settingsAvatarPreview) return;
  if (dataUrl) {
    settingsAvatarPreview.src = dataUrl;
    settingsAvatarPreview.hidden = false;
    if (settingsAvatarPlaceholder) settingsAvatarPlaceholder.hidden = true;
  } else {
    settingsAvatarPreview.removeAttribute("src");
    settingsAvatarPreview.hidden = true;
    if (settingsAvatarPlaceholder) settingsAvatarPlaceholder.hidden = false;
  }
}

async function loadGlobalAvatar() {
  if (!invoke) return;
  try {
    const dataUrl = await invoke("settings_global_avatar");
    showAvatarPreview(dataUrl || "");
    if (settingsAvatarStatus) {
      settingsAvatarStatus.textContent = dataUrl ? "Global avatar loaded." : "No avatar set.";
    }
  } catch (err) {
    console.debug("global avatar load failed", err);
  }
}

function previewAvatarPathInput() {
  const path = settingsAvatarPath ? settingsAvatarPath.value.trim() : "";
  if (path) showAvatarPreview(pathToFileUrl(path));
}

async function handleApplyGlobalAvatar() {
  if (!invoke) return;
  const path = settingsAvatarPath ? settingsAvatarPath.value.trim() : "";
  if (!path) {
    showToast("Browse for an avatar first");
    return;
  }
  if (settingsAvatarApply) settingsAvatarApply.disabled = true;
  try {
    await invoke("settings_set_global_avatar", { path });
    if (settingsAvatarPath) settingsAvatarPath.value = "";
    await loadGlobalAvatar();
    showToast("Avatar applied globally");
  } catch (err) {
    showToast(`Avatar failed: ${err}`);
  } finally {
    if (settingsAvatarApply) settingsAvatarApply.disabled = false;
  }
}

function clearTutorialHighlight() {
  if (tutorialTimer) {
    clearTimeout(tutorialTimer);
    tutorialTimer = null;
  }
  if (tutorialHighlight) {
    tutorialHighlight.classList.remove("tutorial-highlight");
    tutorialHighlight = null;
  }
  document.querySelectorAll(".tutorial-highlight").forEach((node) => {
    node.classList.remove("tutorial-highlight");
  });
}

function tutorialStepsNow() {
  if (!tutorialApi) return [];
  return tutorialApi.steps(appPlatform);
}

function renderTutorialStep() {
  const steps = tutorialStepsNow();
  if (!steps.length || tutorialIndex >= steps.length) {
    finishTutorial();
    return;
  }
  const step = steps[tutorialIndex];
  clearTutorialHighlight();
  if (step.view && currentView !== step.view) switchView(step.view);
  if (tutorialTitle) tutorialTitle.textContent = step.title;
  if (tutorialBody) tutorialBody.textContent = step.body;
  if (tutorialStepCount) tutorialStepCount.textContent = `${tutorialIndex + 1} / ${steps.length}`;
  if (tutorialBack) tutorialBack.disabled = tutorialIndex === 0;
  if (tutorialNext) {
    tutorialNext.textContent = tutorialIndex === steps.length - 1 ? "Finish" : "Next";
  }
  if (tutorialModal) tutorialModal.hidden = false;
  tutorialTimer = setTimeout(() => {
    const target = document.querySelector(step.selector);
    if (!target) return;
    target.classList.add("tutorial-highlight");
    tutorialHighlight = target;
    try {
      target.scrollIntoView({ block: "nearest", behavior: "auto" });
    } catch (err) {
      console.debug("tutorial scroll failed", err);
    }
  }, 140);
}

function startTutorial() {
  tutorialIndex = 0;
  renderTutorialStep();
}

function finishTutorial() {
  clearTutorialHighlight();
  if (tutorialModal) tutorialModal.hidden = true;
  if (invoke) {
    invoke("set_setting", { key: "tutorial_seen", value: "True" }).catch(
      (err) => console.debug("tutorial seen save failed", err)
    );
  }
}

function handleTutorialNext() {
  const steps = tutorialStepsNow();
  if (tutorialIndex + 1 >= steps.length) {
    finishTutorial();
    return;
  }
  tutorialIndex += 1;
  renderTutorialStep();
}

function handleTutorialBack() {
  if (tutorialIndex <= 0) return;
  tutorialIndex -= 1;
  renderTutorialStep();
}

async function detectLegacyImportCandidates(announce) {
  if (!invoke || !legacyImportStatus) return;
  try {
    const candidates = (await invoke("legacy_data_candidates")) || [];
    if (!candidates.length) {
      if (announce) {
        legacyImportStatus.textContent = "No legacy SteaMidra data folder detected.";
        showToast("No legacy SteaMidra data folder detected");
      } else if (!legacyImportStatus.textContent.trim() || legacyImportStatus.textContent === "No legacy data selected.") {
        legacyImportStatus.textContent = "No legacy SteaMidra data folder detected.";
      }
      return;
    }
    const first = candidates[0];
    if (!legacyImportPath.value.trim()) legacyImportPath.value = first.path;
    legacyImportStatus.textContent = `Found legacy data at ${first.path} (${first.files} file(s))`;
    if (announce) showToast(`Found legacy data (${candidates.length} folder(s))`);
  } catch (err) {
    legacyImportStatus.textContent = `Legacy detection failed: ${err}`;
  }
}

async function handleLegacyImport() {
  if (!invoke || !legacyImportPath) return;
  const source = legacyImportPath.value.trim();
  if (!source) {
    showToast("Select a legacy SteaMidra data folder first");
    return;
  }
  legacyImportRun.disabled = true;
  legacyImportStatus.textContent = "Importing legacy data...";
  try {
    const report = await invoke("import_legacy_data", {
      source,
      overwrite: Boolean(legacyImportOverwrite && legacyImportOverwrite.checked),
    });
    const parts = [`Imported ${report.imported_files} file(s)`];
    if (report.skipped_files) parts.push(`skipped ${report.skipped_files}`);
    if (report.errors && report.errors.length) parts.push(`${report.errors.length} error(s)`);
    const message = parts.join(", ");
    legacyImportStatus.textContent = message;
    showToast(message);
    if (report.imported_files > 0 || (report.errors && report.errors.length)) {
      await loadSettings();
      await loadLibrary();
      await refreshRecentFiles();
    }
  } catch (err) {
    legacyImportStatus.textContent = `Import failed: ${err}`;
    showToast(`Legacy import failed: ${err}`);
  } finally {
    legacyImportRun.disabled = false;
  }
}

async function loadSettings() {
  if (!invoke) return;
  settingsList.replaceChildren();
  const loading = document.createElement("p");
  loading.className = "muted";
  loading.textContent = "Loading settings...";
  settingsList.appendChild(loading);
  try {
    settingsFields = await invoke("list_settings");
    settingsFields.sort((a, b) => {
      if (a.key === "steam_path") return -1;
      if (b.key === "steam_path") return 1;
      return 0;
    });
    syncThemeFromFields();
    renderSettings();
    await loadAutoBackupSettings();
    fillProviderKeyInputs();
    await refreshRyuuSessionStatus();
    await loadGlobalAvatar();
    if (!legacyImportChecked) {
      legacyImportChecked = true;
      await detectLegacyImportCandidates(false);
    }
  } catch (err) {
    settingsList.replaceChildren();
    const error = document.createElement("p");
    error.className = "muted";
    error.textContent = `Failed to load settings: ${err}`;
    settingsList.appendChild(error);
  }
}

function renderSettings() {
  renderSettingsPanels();
  if (currentSettingsTab === "theme") {
    renderThemeGrid();
    return;
  }
  if (currentSettingsTab === "updates") return;
  settingsList.replaceChildren();
  const handledKeys = new Set([
    "morrenus_key",
    "ryuu_key",
    "ryuu_api_key",
    "ryuu_session",
    "depotbox_key",
    "steam_web_api_key",
    "manifesthub_api_key",
  ]);
  const fields = settingsFields.filter(
    (field) =>
      settingTabFor(field) === currentSettingsTab &&
      !(currentSettingsTab === "paths" && handledKeys.has(field.key))
  );
  if (!fields.length) {
    const empty = document.createElement("p");
    empty.className = "muted";
    empty.textContent = "No settings in this section.";
    settingsList.appendChild(empty);
    return;
  }
  for (const field of fields) {
    const row = document.createElement("div");
    row.className = "setting-row";

    const label = document.createElement("div");
    label.className = "setting-label";
    const heading = document.createElement("div");
    heading.className = "setting-heading";
    heading.textContent = field.label || field.key;
    if (field.secret) {
      const tag = document.createElement("span");
      tag.className = "tag";
      tag.textContent = "encrypted";
      heading.appendChild(tag);
    }
    label.appendChild(heading);
    const key = document.createElement("span");
    key.className = "setting-key";
    key.textContent = field.key;
    label.appendChild(key);
    row.appendChild(label);

    const control = document.createElement("div");
    control.className = "setting-control";
    let input;
    if (field.key === "language") {
      input = document.createElement("select");
      const options = i18nLanguageOptions.length
        ? i18nLanguageOptions
        : [{ code: "en", label: "English" }, { code: "Auto", label: "Auto" }];
      for (const option of options) {
        const choice = document.createElement("option");
        choice.value = option.code;
        choice.textContent = option.label;
        input.appendChild(choice);
      }
      const current = field.value || "en";
      input.value = [...input.options].some((option) => option.value === current)
        ? current
        : "en";
    } else if (field.kind === "bool") {
      input = document.createElement("input");
      input.type = "checkbox";
      const defaultOn = field.key === "close_to_tray";
      input.checked = field.value === "" ? defaultOn : field.value === "True";
    } else {
      input = document.createElement("input");
      input.type = field.secret ? "password" : "text";
      if (field.secret && field.value === "[ENCRYPTED]") {
        input.placeholder = "Saved (encrypted) - type to replace";
        input.value = "";
      } else {
        input.value = field.value || "";
      }
      input.disabled = field.kind === "dict";
      if (field.kind === "dict") input.placeholder = "(map value)";
    }
    if (!input.id) input.id = `setting-${field.key}`;
    control.appendChild(input);
    row.appendChild(control);

    const saveCurrent = async () => {
      const value = field.kind === "bool"
        ? (input.checked ? "true" : "false")
        : input.value;
      save.disabled = true;
      try {
        await invoke("set_setting", { key: field.key, value });
        field.value = field.kind === "bool"
          ? (input.checked ? "True" : "False")
          : (field.secret ? "[ENCRYPTED]" : value);
        if (field.key === "language") {
          await applyLanguage(value);
          showToast(t("Language updated"));
        } else {
          showToast(`${t("Saved")} ${field.label || field.key}`);
        }
        if (field.key === "steam_path") {
          await refreshInfo();
          await loadLibrary();
        } else if (field.secret) {
          input.value = "";
          input.placeholder = t("Saved (encrypted) - type to replace");
        }
      } catch (err) {
        showToast(`${t("Save failed")}: ${err}`);
      } finally {
        save.disabled = false;
      }
    };
    const save = makeButton(t("Save"), "primary", saveCurrent);
    if (field.key === "language") {
      input.addEventListener("change", saveCurrent);
    }
    if (nativePickers && field.kind !== "bool" && field.kind !== "dict") {
      const pickerSpec = nativePickers.SETTING_PICKERS[field.key];
      if (pickerSpec) {
        nativePickers.attachPickerButton(input, pickerSpec, {
          ariaLabel: field.label || field.key,
          onPicked: async () => {
            await saveCurrent();
            if (field.key === "custom_background_image") syncThemeFromFields();
          },
          onError: reportPickerError,
        });
      }
    }
    row.appendChild(save);
    settingsList.appendChild(row);
  }
}

function appendAddLog(line) {
  const text = String(line ?? "");
  const prefix = addLog.textContent && !addLog.textContent.endsWith("\n") ? "\n" : "";
  addLog.textContent += prefix + text + "\n";
  addLog.scrollTop = addLog.scrollHeight;
  recordGlobalLog(text, "add-game");
}

function formatBytes(value) {
  let bytes = Number(value || 0);
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let unit = -1;
  do {
    bytes /= 1024;
    unit += 1;
  } while (bytes >= 1024 && unit < units.length - 1);
  return `${bytes.toFixed(bytes >= 10 ? 1 : 2)} ${units[unit]}`;
}

function updateSourceFields() {
  const kind = addSource.value;
  addLocalField.hidden = kind !== "local";
  addKeyField.hidden = kind === "local" || kind === "freelua";
  addPremiumField.hidden = kind !== "ryuu";
  if (addKey) {
    addKey.placeholder =
      kind === "ryuu"
        ? "Ryuu key (optional with saved key or Discord login)"
        : kind === "hubcap"
          ? "Hubcap API key"
          : kind === "depotbox"
            ? "DepotBox API key"
            : "Key";
  }
}

function setAddTaskState(stage, options = {}) {
  const normalized =
    stage === "metadata" ? "resolving" : String(stage || "idle");
  addTaskState.className = `queue-state ${normalized}`;
  addTaskState.textContent = normalized;
  if (options.name !== undefined) {
    addTaskName.textContent = options.name || "Ready to add";
  }
  if (options.appId !== undefined) {
    addTaskAppId.textContent = options.appId ? `App ${options.appId}` : "";
  }
  if (options.detail !== undefined) {
    addProgressText.textContent = options.detail;
  }
  if (options.percent !== undefined) {
    const pct = Math.max(0, Math.min(100, Number(options.percent) || 0));
    addProgressBar.style.width = `${pct}%`;
  }
  if (options.showCancel !== undefined) {
    addCancel.hidden = !options.showCancel;
    if (!options.showCancel) {
      addCancel.disabled = true;
    } else if (!activeAddCancelling) {
      addCancel.disabled = false;
    }
  }
}

function resetAddProgress() {
  setAddTaskState("idle", {
    name: "Ready to add",
    appId: "",
    detail: "Fill the form and start adding a game.",
    percent: 0,
    showCancel: false,
  });
}

async function handleAddSubmit(event) {
  event.preventDefault();
  if (!invoke) {
    showToast("Tauri runtime unavailable");
    return;
  }
  if (!requireSetupReady()) return;
  const appId = addAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  const kind = addSource.value;
  let source;
  if (kind === "local") {
    const path = addLocalPath.value.trim();
    if (!path) {
      showToast("Enter the local .lua or .zip path");
      return;
    }
    source = { kind: "local", path };
  } else if (kind === "freelua") {
    source = { kind: "freelua" };
  } else if (kind === "ryuu") {
    const key = addKey.value.trim();
    source = {
      kind: "ryuu",
      key,
      premium: addPremium.checked,
      branch: null,
      file_type: null,
    };
  } else {
    const key = addKey.value.trim();
    if (!key) {
      showToast(`Enter the ${kind} API key`);
      return;
    }
    source = { kind, key };
  }
  const queueInstead = addQueue.checked;
  const request = {
    app_id: appId,
    game_name: addName.value.trim() || null,
    source,
    library_path: null,
    build_id: addBuildId.value.trim() || null,
    manifest_overrides: {},
    pin_manifests: addPinManifests.checked,
    write_acf: addWriteAcf.checked,
    use_hubcap: false,
    hubcap_key: kind === "hubcap" ? addKey.value.trim() : null,
    manifesthub_key: null,
    download_content: !queueInstead && addDownloadContent.checked,
    use_cm: addUseCm.checked,
    output_root: addOutputRoot.value.trim() || null,
  };
  activeAddAppId = appId;
  activeAddCancelling = false;
  addSubmit.disabled = true;
  addLog.textContent = "";
  const initialName = addName.value.trim() || `App ${appId}`;
  setAddTaskState("resolving", {
    name: initialName,
    appId,
    detail: request.download_content
      ? "Resolving Lua, manifests and keys..."
      : "Adding metadata and manifests...",
    percent: 0,
    showCancel: false,
  });
  appendAddLog(`[desktop] Starting Add Game for ${appId}`);
  try {
    const result = await invoke("add_game", { request });
    appendAddLog(`[desktop] Done: ${result.game_name || result.app_id}`);
    if (queueInstead) {
      try {
        const item = await invoke("queue_enqueue", {
          appId,
          name: result.game_name || addName.value.trim() || "",
          source: kind,
        });
        appendAddLog(`[desktop] Queued ${item.name} (${item.app_id})`);
        setAddTaskState("queued", {
          name: item.name || result.game_name || initialName,
          appId: String(item.app_id || appId),
          detail: "Queued in Downloads — start the queue there",
          percent: 0,
          showCancel: false,
        });
        showToast(`Queued ${item.name}`);
        await loadQueue();
      } catch (queueErr) {
        appendAddLog(`[error] Queue failed: ${queueErr}`);
        setAddTaskState("failed", {
          name: result.game_name || initialName,
          appId,
          detail: `Queue failed: ${queueErr}`,
          showCancel: false,
        });
        showToast(`Queue failed: ${queueErr}`);
      }
    } else if (result.download) {
      appendAddLog(
        `[desktop] Download finished: ${result.download.completed_depots}/${result.download.total_depots} depot(s), ${result.download.downloaded_bytes} bytes`
      );
      setAddTaskState("done", {
        name: result.game_name || initialName,
        appId: String(result.app_id || appId),
        detail: `Downloaded ${result.download.completed_depots}/${result.download.total_depots} depot(s) · ${formatBytes(result.download.downloaded_bytes)}`,
        percent: 100,
        showCancel: false,
      });
      showToast(`Added ${result.game_name || result.app_id}`);
    } else if (result.download_skipped) {
      appendAddLog(`[desktop] ${result.download_skipped}`);
      setAddTaskState("done", {
        name: result.game_name || initialName,
        appId: String(result.app_id || appId),
        detail: result.download_skipped,
        percent: 100,
        showCancel: false,
      });
      showToast(`Added ${result.game_name || result.app_id} — install through Steam`);
    } else {
      setAddTaskState("done", {
        name: result.game_name || initialName,
        appId: String(result.app_id || appId),
        detail: result.missing_depots && result.missing_depots.length
          ? "Added to Steam library · some manifests are missing — install through Steam"
          : "Metadata and manifests ready",
        percent: 100,
        showCancel: false,
      });
      showToast(`Added ${result.game_name || result.app_id}`);
    }
    await loadLibrary();
    if (kind === "local") await refreshRecentFiles();
  } catch (err) {
    const message = String(err?.message || err);
    const canceled = /cancel/i.test(message);
    appendAddLog(`[error] ${message}`);
    setAddTaskState(canceled ? "cancelled" : "failed", {
      name: initialName,
      appId,
      detail: canceled ? "Download canceled" : message,
      showCancel: false,
    });
    showToast(canceled ? "Download canceled" : `Add game failed: ${message}`);
  } finally {
    activeAddAppId = null;
    activeAddCancelling = false;
    addSubmit.disabled = false;
    addCancel.hidden = true;
    addCancel.disabled = true;
  }
}

async function handleAddCancel() {
  if (!invoke || !activeAddAppId) return;
  activeAddCancelling = true;
  addCancel.disabled = true;
  addProgressText.textContent = "Canceling download...";
  appendAddLog("[desktop] Cancellation requested...");
  try {
    const signaled = await invoke("cancel_download", { appId: activeAddAppId });
    appendAddLog(
      signaled ? "[desktop] Cancel signaled" : "[desktop] No active download to cancel"
    );
  } catch (err) {
    appendAddLog(`[error] Cancel failed: ${err}`);
  }
}

async function openSteamUrl(kind, appId, gameName) {
  if (!invoke) return;
  try {
    const url = await invoke("open_steam_url", {
      kind,
      appId: String(appId),
    });
    recordGlobalLog(`[steam] Opened ${url}`, "library");
  } catch (err) {
    showToast(`Could not open Steam: ${err}`);
  }
}

async function checkGameUpdate(game) {
  if (!invoke) return;
  showToast(`Checking for updates for ${game.name || game.app_id}...`);
  try {
    const result = await invoke("check_game_update", { appId: String(game.app_id) });
    recordGlobalLog(`[update] ${result.message}`, "library");
    showToast(result.message || "Update check complete");
    await loadLibrary();
  } catch (err) {
    recordGlobalLog(`[error] update check failed: ${err}`, "library");
    showToast(`Update check failed: ${err}`);
  }
}

async function lureFixAcf(game) {
  if (!invoke) return;
  try {
    const result = await invoke("lure_fix_acf", { appId: String(game.app_id) });
    recordGlobalLog(`[lure] ${result.message}`, "library");
    showToast(result.message || "ACF patched");
  } catch (err) {
    recordGlobalLog(`[error] lure fix failed: ${err}`, "library");
    showToast(`Lure fix failed: ${err}`);
  }
}

async function createStartMenuEntry(game) {
  if (!invoke) return;
  try {
    const result = await invoke("create_start_menu_entry", {
      appId: String(game.app_id),
      gameName: game.name || `App ${game.app_id}`,
    });
    appendToolsLog(`[start-menu] ${result.message}`);
    showToast(result.message || "Start Menu entry created");
  } catch (err) {
    showToast(`Start Menu shortcut failed: ${err}`);
  }
}

function appendBatchLog(line) {
  const text = String(line ?? "");
  const prefix = batchLog.textContent && !batchLog.textContent.endsWith("\n") ? "\n" : "";
  batchLog.textContent += prefix + text + "\n";
  batchLog.scrollTop = batchLog.scrollHeight;
  recordGlobalLog(text, "add");
}

async function refreshRecentFiles() {
  if (!invoke) return;
  try {
    const files = await invoke("recent_files");
    addRecentSelect.replaceChildren();
    const placeholder = document.createElement("option");
    placeholder.value = "";
    placeholder.textContent = files.length ? "Select a recent file" : "No recent files";
    addRecentSelect.appendChild(placeholder);
    for (const file of files) {
      const option = document.createElement("option");
      option.value = file;
      option.textContent = file;
      addRecentSelect.appendChild(option);
    }
  } catch (err) {
    console.debug("recent files failed", err);
  }
}

function renderBatchFiles(files) {
  batchFiles = files;
  batchList.replaceChildren();
  if (!files.length) {
    batchList.textContent = "No importable files found.";
    batchImport.disabled = true;
    return;
  }
  for (const file of files) {
    const row = document.createElement("div");
    row.className = "dlc-row";
    const text = document.createElement("span");
    text.className = "dlc-id";
    text.textContent = file;
    row.appendChild(text);
    batchList.appendChild(row);
  }
  batchImport.disabled = false;
}

async function handleBatchScan() {
  if (!invoke) return;
  const folder = batchFolder.value.trim();
  if (!folder) {
    showToast("Enter a folder to scan");
    return;
  }
  try {
    const files = await invoke("batch_scan_folder", { path: folder });
    renderBatchFiles(files || []);
    appendBatchLog(`[batch] Found ${(files || []).length} importable file(s)`);
  } catch (err) {
    appendBatchLog(`[error] Scan failed: ${err}`);
    showToast(`Scan failed: ${err}`);
  }
}

async function handleBatchImport() {
  if (!invoke || !batchFiles.length) return;
  batchImport.disabled = true;
  batchScan.disabled = true;
  appendBatchLog(`[batch] Importing ${batchFiles.length} file(s)...`);
  try {
    const report = await invoke("batch_import", { files: batchFiles });
    appendBatchLog(
      `[batch] Done: ${report.succeeded.length} succeeded, ${report.failed.length} failed (total ${report.total})`
    );
    showToast(
      `Bulk import finished: ${report.succeeded.length} succeeded, ${report.failed.length} failed`
    );
    await loadLibrary();
    await refreshRecentFiles();
  } catch (err) {
    appendBatchLog(`[error] Import failed: ${err}`);
    showToast(`Bulk import failed: ${err}`);
  } finally {
    batchImport.disabled = batchFiles.length === 0;
    batchScan.disabled = false;
  }
}

async function initAddEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("add-game-log", (event) => {
    appendAddLog(event.payload);
  });
  await window.__TAURI__.event.listen("batch-log", (event) => {
    appendBatchLog(event.payload);
  });
  await window.__TAURI__.event.listen("add-game-state", (event) => {
    const data = event.payload || {};
    const stage = data.stage === "metadata" ? "resolving" : data.stage || "resolving";
    const name =
      data.game_name || addTaskName.textContent || "Ready to add";
    const appId = data.app_id || activeAddAppId || "";
    if (stage === "downloading") {
      setAddTaskState("downloading", {
        name,
        appId,
        detail: data.status || "Downloading game content...",
        percent: 0,
        showCancel: true,
      });
    } else {
      setAddTaskState("resolving", {
        name,
        appId,
        detail: data.status || "Resolving Lua, manifests and keys...",
        percent: 0,
        showCancel: false,
      });
    }
  });
  await window.__TAURI__.event.listen("download-progress", (event) => {
    const data = event.payload || {};
    const percent = Number(data.percent || 0);
    const totalDepots = Number(data.total_depots || 0);
    const completed = Number(data.completed_depots || 0);
    const currentDepot = totalDepots ? Math.min(completed + 1, totalDepots) : 0;
    const bytesTotal = Number(data.bytes_total || 0);
    const bytesText = bytesTotal > 0
      ? ` · ${formatBytes(data.bytes_current)} / ${formatBytes(bytesTotal)}`
      : "";
    const detail = totalDepots
      ? `Depot ${currentDepot}/${totalDepots}${bytesText} · ${percent}%`
      : `${percent}%`;
    setAddTaskState("downloading", {
      detail: activeAddCancelling ? "Canceling download..." : detail,
      percent,
      showCancel: true,
    });
  });
}

function populateFixGames() {
  const current = fixGameSelect.value;
  fixGameSelect.replaceChildren();
  fixGameSelect.appendChild(new Option("Manual entry", ""));
  for (const game of games) {
    if (!game.installed || !game.path) continue;
    const option = new Option(`${game.name} (${game.app_id})`, String(game.app_id));
    option.dataset.path = game.path;
    option.dataset.name = game.name || `App ${game.app_id}`;
    fixGameSelect.appendChild(option);
  }
  if ([...fixGameSelect.options].some((option) => option.value === current)) {
    fixGameSelect.value = current;
  }
}

function updateFixGseFields() {
  const advanced = fixEmuModeValue() === "coldclient_advanced";
  if (fixGsePanel) fixGsePanel.hidden = !advanced;
  const login = fixGseAuth.value === "login";
  fixGseUserField.hidden = !login;
  fixGsePassField.hidden = !login;
}

function appendFixLog(line) {
  const text = String(line ?? "");
  const prefix = fixLog.textContent && !fixLog.textContent.endsWith("\n") ? "\n" : "";
  fixLog.textContent += prefix + text + "\n";
  fixLog.scrollTop = fixLog.scrollHeight;
  recordGlobalLog(text, "fix-game");
}

function clearDlcResults() {
  fixDlcBox.replaceChildren();
  fixDlcBox.hidden = true;
}

function renderDlcRows(rows) {
  clearDlcResults();
  if (!rows.length) return;
  for (const row of rows) {
    const item = document.createElement("div");
    item.className = "dlc-row";
    const name = document.createElement("span");
    name.className = "dlc-name";
    name.textContent = row.name || `DLC ${row.id}`;
    item.appendChild(name);
    const id = document.createElement("span");
    id.className = "dlc-id";
    id.textContent = `ID ${row.id}`;
    item.appendChild(id);
    if (row.in_applist) {
      const local = document.createElement("span");
      local.className = "dlc-local";
      local.textContent = "Local";
      item.appendChild(local);
    }
    const kind = document.createElement("span");
    kind.className = "dlc-kind";
    kind.textContent = String(row.kind || "").replace("_", " ");
    item.appendChild(kind);
    fixDlcBox.appendChild(item);
  }
  fixDlcBox.hidden = false;
}

function fixTarget() {
  const appId = fixAppId.value.trim();
  const gameDir = fixGameDir.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return null;
  }
  if (!gameDir) {
    showToast("Enter the game folder");
    return null;
  }
  return { appId, gameDir };
}

async function runFixAction(label, action) {
  if (!invoke) {
    showToast("Tauri runtime unavailable");
    return;
  }
  for (const button of fixActionButtons) button.disabled = true;
  fixStatus.textContent = label;
  try {
    await action();
  } catch (err) {
    appendFixLog(`[error] ${err}`);
    fixStatus.textContent = "Failed";
    showToast(`${label} failed: ${err}`);
  } finally {
    for (const button of fixActionButtons) button.disabled = false;
  }
}

async function handleFixSubmit() {
  if (!requireSetupReady()) return;
  const target = fixTarget();
  if (!target) return;
  const request = {
    app_id: target.appId,
    game_dir: target.gameDir,
    emu_mode: fixEmuModeValue(),
    language: fixLanguage.value.trim() || "english",
    player_name: fixPlayerName.value.trim() || "Player",
    steam_id: fixSteamId.value.trim() || "76561198001737783",
    steam_web_api_key: null,
    skip_drm_check: fixSkipDrm.checked || target.appId === "0",
    skip_steamstub: !fixAutoSteamstub.checked,
    steamless_experimental: fixSteamlessExp.checked,
    skip_goldberg_update: !fixGoldbergUpdate.checked,
    create_launch_bat: fixLaunchBat.checked,
    simple_settings: fixSimpleSettings.checked,
    linux_native: fixLinuxNative.checked,
    gse_auth_mode: fixGseAuth.value,
    gse_username: fixGseUsername.value.trim(),
    gse_password: fixGsePassword.value,
    avatar_path: fixAvatar.value.trim() || null,
  };
  await runFixAction("Running Fix Game...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog(`[desktop] Fix Game for app ${target.appId}`);
    const result = await invoke("fix_game", { request });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.ok ? "Complete" : "Failed";
    showToast(result.message);
    if (result.ok) await loadLibrary();
  });
}

async function handleRestore() {
  const target = fixTarget();
  if (!target) return;
  if (!window.confirm(`Restore backups and remove launch scripts in ${target.gameDir}?`)) return;
  await runFixAction("Restoring...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog("[desktop] Restoring game folder...");
    const result = await invoke("restore_fix", { gameDir: target.gameDir });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.restored ? "Restored" : "Nothing to restore";
    showToast(result.message);
  });
}

async function handleCheckDrm() {
  const appId = fixAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  await runFixAction("Checking DRM...", async () => {
    appendFixLog(`[desktop] Checking store DRM for app ${appId}`);
    const report = await invoke("check_drm", { appId });
    appendFixLog(`[desktop] DRM: ${report.result.toUpperCase()} — ${report.message}`);
    fixStatus.textContent = `DRM: ${report.result}`;
    showToast(report.message);
  });
}

async function handleCheckDlc() {
  const appId = fixAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  await runFixAction("Checking DLCs...", async () => {
    clearDlcResults();
    appendFixLog(`[desktop] Checking DLCs for app ${appId}`);
    const rows = await invoke("check_dlc", { appId, useCm: true });
    renderDlcRows(rows);
    appendFixLog(`[desktop] DLC check found ${rows.length} row(s)`);
    fixStatus.textContent = `DLCs: ${rows.length}`;
    showToast(`Found ${rows.length} DLC(s)`);
  });
}

async function handleMultiplayerFix() {
  const gameName = fixGameName.value.trim();
  if (!gameName) {
    showToast("Enter the game name");
    return;
  }
  await runFixAction("Searching Online-Fix...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog(`[desktop] Searching Online-Fix for ${gameName}`);
    const ok = await invoke("multiplayer_fix", { request: { game_name: gameName } });
    appendFixLog(ok ? "[desktop] Multiplayer Fix finished" : "[desktop] Multiplayer Fix failed");
    fixStatus.textContent = ok ? "Done" : "Failed";
  });
}

async function handleCrackFix() {
  const target = fixTarget();
  if (!target) return;
  const gameName = fixGameName.value.trim();
  if (!gameName) {
    showToast("Enter the game name");
    return;
  }
  if (!window.confirm(`Apply a Crack Fix to ${target.gameDir}?`)) return;
  const request = {
    game_name: gameName,
    game_folder: target.gameDir,
    game_index: Math.max(0, Number(fixCrackGameIndex.value || 0)),
    fix_index: Math.max(0, Number(fixCrackFixIndex.value || 0)),
  };
  await runFixAction("Applying Crack Fix...", async () => {
    clearDlcResults();
    appendFixLog(`[desktop] Applying Crack Fix for ${gameName}`);
    const result = await invoke("apply_crack_fix", { request });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.ok ? "Crack Fix applied" : "Crack Fix failed";
    showToast(result.message);
  });
}

async function handleSteamStubUnpack() {
  const gameDir = fixGameDir.value.trim();
  if (!gameDir) {
    showToast("Enter the game folder");
    return;
  }
  await runFixAction("Removing SteamStub DRM...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog(`[desktop] Running Steamless on ${gameDir}`);
    const result = await invoke("fix_unpack_steamstub", {
      gameDir,
      experimental: fixSteamlessExp.checked,
    });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.ok ? "SteamStub unpacked" : "SteamStub unpack failed";
    showToast(result.message);
  });
}

async function handleSteamAuto() {
  const gameDir = fixGameDir.value.trim();
  const appId = fixAppId.value.trim();
  if (!gameDir) {
    showToast("Enter the game folder");
    return;
  }
  if (appId && !/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  const mode = fixSteamautoMode.value;
  if (
    mode === "full" &&
    !window.confirm(
      "SteamAutoCrack full mode replaces Steam API files and breaks Steam achievements.\n\n" +
        "Prefer Remove SteamStub DRM for Steam-DRM games. Continue?"
    )
  ) {
    return;
  }
  await runFixAction("Running SteamAutoCrack...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog(`[desktop] Running SteamAutoCrack (${mode}) for app ${appId || "0"}`);
    const result = await invoke("fix_steamauto", {
      request: { app_id: appId, game_dir: gameDir, mode },
    });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.ok
      ? "SteamAutoCrack complete"
      : `SteamAutoCrack failed (${result.returncode})`;
    showToast(result.message);
  });
}

async function loadFixGseIdentity() {
  if (!invoke) return;
  try {
    const identity = await invoke("fix_gse_identity");
    const name = String(identity?.name || "").trim();
    const steamId = String(identity?.steam_id || "").trim();
    if (name && (!fixPlayerName.value.trim() || fixPlayerName.value.trim() === "Player")) {
      fixPlayerName.value = name;
    }
    if (
      steamId &&
      (!fixSteamId.value.trim() || fixSteamId.value.trim() === "76561198001737783")
    ) {
      fixSteamId.value = steamId;
    }
  } catch (err) {
    console.debug("gse identity load failed", err);
  }
}

async function checkLuaFolderMigration() {
  if (!invoke) return;
  try {
    const data = await invoke("check_lua_folder_migration");
    const names = Array.isArray(data?.new) ? data.new : [];
    if (!names.length) return;
    const confirmed = window.confirm(
      `Found ${names.length} .lua file(s) in the SteamTools/OST folder (Steam/config/lua). Move them to stplug-in so LumaCore loads them?`
    );
    if (confirmed) {
      const result = await invoke("migrate_lua_folder", { files: names });
      if (result?.message) {
        appendUtilityLog(`[lua-migration] ${result.message}`);
        if (result.ok) showToast(result.message);
        else showToast(`Lua migration failed: ${result.message}`);
      }
    } else {
      await invoke("lua_folder_migration_dismiss", { files: names });
    }
  } catch (err) {
    console.debug("lua folder migration check failed", err);
  }
}

async function initFixEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("fix-log", (event) => {
    appendFixLog(event.payload);
  });
}

function appendQueueLog(line) {
  const text = String(line ?? "");
  const prefix = queueLog.textContent && !queueLog.textContent.endsWith("\n") ? "\n" : "";
  queueLog.textContent += prefix + text + "\n";
  queueLog.scrollTop = queueLog.scrollHeight;
  recordGlobalLog(text, "downloads");
}

const QUEUE_SOURCE_LABELS = { freelua: "MidraEveryDay" };

function queueSourceLabel(source) {
  const text = String(source || "").trim();
  if (!text) return "Unknown";
  return QUEUE_SOURCE_LABELS[text.toLowerCase()] || text;
}

function queueTimestampText(value) {
  const timestamp = Number(value || 0);
  if (!timestamp) return "";
  try {
    return new Date(timestamp * 1000).toLocaleString();
  } catch (err) {
    return "";
  }
}

function queueItemBadge(item) {
  if (item.paused) return "paused";
  return item.state || "queued";
}

function renderQueueRow(item) {
  const row = document.createElement("div");
  row.className = "queue-row";
  row.dataset.queueId = item.id;

  const top = document.createElement("div");
  top.className = "queue-row-top";
  const name = document.createElement("span");
  name.className = "queue-name";
  name.textContent = item.name || `App ${item.app_id}`;
  top.appendChild(name);
  const appId = document.createElement("span");
  appId.className = "queue-appid";
  appId.textContent = `App ${item.app_id}`;
  top.appendChild(appId);
  const badge = document.createElement("span");
  badge.className = `queue-state ${item.state || "queued"}`;
  badge.textContent = queueItemBadge(item);
  top.appendChild(badge);
  row.appendChild(top);

  const meta = document.createElement("div");
  meta.className = "queue-meta";
  const progressText = document.createElement("span");
  progressText.className = "queue-progress-text";
  progressText.textContent = `${Math.round(Number(item.progress || 0))}%`;
  meta.textContent = `Source: ${queueSourceLabel(item.source)} · `;
  meta.appendChild(progressText);
  row.appendChild(meta);

  const track = document.createElement("div");
  track.className = "queue-progress-track";
  const bar = document.createElement("div");
  bar.className = "queue-progress-bar";
  bar.style.width = `${Math.max(0, Math.min(100, Number(item.progress || 0)))}%`;
  track.appendChild(bar);
  row.appendChild(track);

  if (item.error) {
    const error = document.createElement("div");
    error.className = "queue-error";
    error.textContent = item.error;
    row.appendChild(error);
  }

  const actions = document.createElement("div");
  actions.className = "queue-actions";
  const addAction = (label, className, command) => {
    actions.appendChild(
      makeButton(label, className, () => queueItemAction(command, item))
    );
  };
  if (item.state === "downloading") {
    if (item.paused) {
      addAction("Resume", "primary", "queue_resume_item");
    } else {
      addAction("Pause", "", "queue_pause_item");
    }
    addAction("Cancel", "danger", "queue_cancel_item");
  } else if (item.state === "queued") {
    if (item.paused) {
      addAction("Resume", "primary", "queue_resume_item");
    } else {
      addAction("Pause", "", "queue_pause_item");
    }
    addAction("Cancel", "danger", "queue_cancel_item");
  } else if (item.state === "failed") {
    addAction("Retry", "primary", "queue_retry_item");
    addAction("Remove", "danger", "queue_remove_item");
  } else {
    addAction("Remove", "danger", "queue_remove_item");
  }
  row.appendChild(actions);
  return row;
}

function renderHistoryEntry(entry) {
  const row = document.createElement("div");
  row.className = "queue-row history-row";
  const top = document.createElement("div");
  top.className = "queue-row-top";
  const name = document.createElement("span");
  name.className = "queue-name";
  name.textContent = entry.name || `App ${entry.app_id}`;
  top.appendChild(name);
  const appId = document.createElement("span");
  appId.className = "queue-appid";
  appId.textContent = `App ${entry.app_id}`;
  top.appendChild(appId);
  const badge = document.createElement("span");
  const completed = entry.status === "completed";
  badge.className = `queue-state ${completed ? "done" : "failed"}`;
  badge.textContent = entry.status || (completed ? "completed" : "failed");
  top.appendChild(badge);
  row.appendChild(top);

  const meta = document.createElement("div");
  meta.className = "queue-meta";
  const parts = [`Source: ${queueSourceLabel(entry.mode)}`];
  const when = queueTimestampText(entry.timestamp);
  if (when) parts.push(when);
  if (Number(entry.size || 0) > 0) parts.push(formatBytes(Number(entry.size)));
  meta.textContent = parts.join(" · ");
  row.appendChild(meta);

  if (entry.dest_path) {
    const path = document.createElement("div");
    path.className = "queue-path";
    path.textContent = entry.dest_path;
    path.title = entry.dest_path;
    row.appendChild(path);
  }
  if (entry.error) {
    const error = document.createElement("div");
    error.className = "queue-error";
    error.textContent = entry.error;
    row.appendChild(error);
  }
  if (entry.dest_path) {
    const actions = document.createElement("div");
    actions.className = "queue-actions";
    actions.appendChild(
      makeButton("Open folder", "", async () => {
        if (!invoke) return;
        try {
          await invoke("open_folder", { path: entry.dest_path });
        } catch (err) {
          showToast(`Could not open folder: ${err}`);
        }
      })
    );
    row.appendChild(actions);
  }
  return row;
}

function renderQueue() {
  const items = queueView.items || [];
  const active = items.filter((item) => item.state === "downloading");
  const queued = items.filter((item) => item.state === "queued" || item.state === "failed");
  const done = items.filter((item) => item.state === "done");
  const doneKeys = new Set(done.map((item) => `${item.app_id}|completed`));
  const persistent = (queueHistory || []).filter(
    (entry) => !doneKeys.has(`${entry.app_id}|${entry.status}`)
  );
  const combinedHistory = [
    ...done.map((item) => ({
      kind: "queue",
      timestamp: Number(item.started_at || item.added_at || 0),
      item,
    })),
    ...persistent.map((entry) => ({
      kind: "entry",
      timestamp: Number(entry.timestamp || 0),
      entry,
    })),
  ].sort((left, right) => right.timestamp - left.timestamp);
  const failed = items.filter((item) => item.state === "failed").length;
  queueSummary.textContent = `${active.length} active · ${queued.length} queued/failed · ${combinedHistory.length} history · ${queueView.concurrency} worker${queueView.concurrency === 1 ? "" : "s"}${queueView.paused ? " · paused" : ""}${failed ? ` · ${failed} failed` : ""}`;
  queuePauseAll.disabled = queueView.paused || queueRunning;
  queueResumeAll.disabled = !queueView.paused || queueRunning;
  queueStart.disabled = queueRunning;
  queueActiveCount.textContent = String(active.length);
  queueQueueCount.textContent = String(queued.length);
  queueHistoryCount.textContent = String(combinedHistory.length);
  queueClearHistory.disabled = combinedHistory.length === 0;

  queueActiveList.replaceChildren();
  for (const item of active) queueActiveList.appendChild(renderQueueRow(item));
  queueActiveEmpty.hidden = active.length > 0;

  queueQueuedList.replaceChildren();
  for (const item of queued) queueQueuedList.appendChild(renderQueueRow(item));
  queueQueuedEmpty.hidden = queued.length > 0;

  queueHistoryList.replaceChildren();
  for (const entry of combinedHistory) {
    queueHistoryList.appendChild(
      entry.kind === "queue" ? renderQueueRow(entry.item) : renderHistoryEntry(entry.entry)
    );
  }
  queueHistoryEmpty.hidden = combinedHistory.length > 0;
}

async function loadQueue() {
  if (!invoke) {
    queueSummary.textContent = "Tauri runtime unavailable";
    return;
  }
  try {
    const [view, history] = await Promise.all([
      invoke("queue_state"),
      invoke("download_history").catch((err) => {
        console.debug("download history load failed", err);
        return [];
      }),
    ]);
    queueView = view;
    queueHistory = Array.isArray(history) ? history : [];
    renderQueue();
  } catch (err) {
    queueSummary.textContent = `Queue load failed: ${err}`;
  }
}

async function queueAction(command, args = {}) {
  if (!invoke) return;
  try {
    queueView = await invoke(command, args);
    renderQueue();
  } catch (err) {
    appendQueueLog(`[error] ${err}`);
    showToast(`Queue action failed: ${err}`);
  }
}

async function queueItemAction(command, item) {
  if (command === "queue_cancel_item" && item.state === "downloading") {
    if (!window.confirm(`Cancel the active download for ${item.name || item.app_id}?`)) return;
  }
  await queueAction(command, { itemId: item.id });
}

async function handleQueueStart() {
  if (!invoke || queueRunning) return;
  queueRunning = true;
  queueStart.disabled = true;
  queuePauseAll.disabled = true;
  queueResumeAll.disabled = true;
  queueStatus.textContent = "Running queue...";
  appendQueueLog("[desktop] Starting queue...");
  try {
    const result = await invoke("queue_run", { useCm: queueUseCm.checked });
    appendQueueLog(`[desktop] ${result.message}`);
    queueStatus.textContent = result.message;
    showToast(result.message);
    await loadLibrary();
  } catch (err) {
    appendQueueLog(`[error] ${err}`);
    queueStatus.textContent = "Queue failed";
    showToast(`Queue failed: ${err}`);
  } finally {
    queueRunning = false;
    queueStart.disabled = false;
    await loadQueue();
    renderQueue();
  }
}

async function handleQueueClearHistory() {
  if (!invoke) return;
  try {
    queueView = await invoke("queue_state");
    const doneIds = (queueView.items || [])
      .filter((item) => item.state === "done")
      .map((item) => item.id);
    for (const itemId of doneIds) {
      queueView = await invoke("queue_remove_item", { itemId });
    }
    await invoke("download_history_clear");
    await loadQueue();
    showToast("Download history cleared");
  } catch (err) {
    appendQueueLog(`[error] ${err}`);
    showToast(`Clear history failed: ${err}`);
  }
}

async function handleQueueEnqueue() {
  if (!invoke) return;
  const appId = queueAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  try {
    const item = await invoke("queue_enqueue", {
      appId,
      name: queueName.value.trim(),
      source: queueSource.value,
    });
    appendQueueLog(`[desktop] Queued ${item.name} (${item.app_id})`);
    queueAppId.value = "";
    queueName.value = "";
    await loadQueue();
    showToast(`Queued ${item.name}`);
  } catch (err) {
    appendQueueLog(`[error] ${err}`);
    showToast(`Queue failed: ${err}`);
  }
}

function updateQueueProgress(payload) {
  const appId = String(payload.app_id || "");
  const item = (queueView.items || []).find(
    (row) => String(row.app_id) === appId
  );
  if (!item) return;
  item.progress = Number(payload.percent || 0);
  if (item.state !== "downloading" && !item.paused) {
    item.state = "downloading";
    renderQueue();
    return;
  }
  const row = [...document.querySelectorAll(".queue-row")].find(
    (element) => element.dataset.queueId === item.id
  );
  if (!row) return;
  const bar = row.querySelector(".queue-progress-bar");
  if (bar) bar.style.width = `${Math.min(100, Math.max(0, item.progress))}%`;
  const text = row.querySelector(".queue-progress-text");
  if (text) text.textContent = `${Math.round(item.progress)}%`;
}

async function initQueueEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("queue-log", (event) => {
    appendQueueLog(event.payload);
  });
  await window.__TAURI__.event.listen("queue-progress", (event) => {
    updateQueueProgress(event.payload || {});
  });
  await window.__TAURI__.event.listen("queue-state", (event) => {
    const payload = event.payload || {};
    if (payload && Array.isArray(payload.items)) {
      queueView = payload;
      renderQueue();
    }
  });
}

function appendStoreLog(line) {
  const text = String(line ?? "");
  const prefix = storeLog.textContent && !storeLog.textContent.endsWith("\n") ? "\n" : "";
  storeLog.textContent += prefix + text + "\n";
  storeLog.scrollTop = storeLog.scrollHeight;
  recordGlobalLog(text, "store");
}

function formatProviderTime(epoch) {
  const seconds = Number(epoch || 0);
  if (!seconds) return "never";
  try {
    return new Date(seconds * 1000).toLocaleString();
  } catch (err) {
    return "unknown";
  }
}

async function loadProviderCacheStatus() {
  if (!invoke || !storeProviderStatus) return;
  try {
    const data = await invoke("provider_cache_status");
    const cacheLabel = data.available
      ? `Depot keys: ready (${Number(data.size_bytes || 0).toLocaleString()} bytes)`
      : "Depot key cache: unavailable";
    const parts = [
      cacheLabel,
      `last attempt ${formatProviderTime(data.last_attempt_at)}`,
      `last success ${formatProviderTime(data.last_success_at)}`,
    ];
    if (data.last_error) parts.push(`last error: ${data.last_error}`);
    storeProviderStatus.textContent = parts.join(" • ");
  } catch (err) {
    storeProviderStatus.textContent = `Provider cache status failed: ${err}`;
  }
}

function renderStoreStatus(status) {
  const data = status || {};
  storeStatus.textContent = `${data.games || 0} games · ${data.names || 0} names · ${data.dlc_names || 0} DLC names · Hubcap ${data.has_hubcap ? "connected" : "not connected"}`;
  storeDisconnect.disabled = !data.has_hubcap;
}

function prefillAddFromStore(game) {
  addAppId.value = String(game.app_id || "");
  addName.value = game.name || "";
  addSource.value = game.source === "hubcap" ? "hubcap" : "freelua";
  updateSourceFields();
  switchView("add");
  showToast(`Loaded ${game.name || game.app_id} into Add Game`);
}

const storeCoverCache = new Map();
const STEAM_COVER_TEMPLATES = [
  "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/library_600x900.jpg",
  "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg",
  "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/capsule_616x353.jpg",
  "https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/header.jpg",
];

function storeCoverUrls(game) {
  const urls = [];
  if (game.image_url) urls.push(game.image_url);
  if (game.app_id) {
    for (const template of STEAM_COVER_TEMPLATES) {
      urls.push(template.replace("{id}", encodeURIComponent(String(game.app_id))));
    }
  }
  return urls;
}

function attachStoreCover(container, game) {
  const placeholder = document.createElement("span");
  placeholder.textContent = storeState.imagesHidden ? "Images hidden" : "No cover";
  container.appendChild(placeholder);
  if (storeState.imagesHidden) return;
  const coverUrls = storeCoverUrls(game);
  if (!coverUrls.length) return;
  const image = document.createElement("img");
  image.alt = `${game.name || game.app_id} cover`;
  image.loading = "lazy";
  image.style.opacity = "0";
  let urlIndex = 0;
  let resolving = false;
  image.addEventListener("load", () => {
    image.style.opacity = "1";
    placeholder.style.display = "none";
  });
  image.addEventListener("error", async () => {
    urlIndex += 1;
    if (urlIndex < coverUrls.length) {
      image.src = coverUrls[urlIndex];
      return;
    }
    if (resolving || !game.app_id) {
      image.remove();
      placeholder.style.display = "";
      return;
    }
    resolving = true;
    const cacheKey = String(game.app_id);
    let resolved = storeCoverCache.get(cacheKey);
    if (resolved === undefined) {
      resolved = "";
      if (invoke) {
        try {
          resolved = (await invoke("store_cover", { appId: Number(game.app_id) })) || "";
        } catch (err) {
          console.debug("store cover lookup failed", game.app_id, err);
        }
      }
      if (storeCoverCache.size > 1000) storeCoverCache.clear();
      storeCoverCache.set(cacheKey, resolved);
    }
    if (resolved) {
      image.src = resolved;
    } else {
      image.remove();
      placeholder.style.display = "";
    }
  });
  image.src = coverUrls[0];
  container.appendChild(image);
}

function storeSourceBadge(game) {
  return game.source === "hubcap"
    ? "Hubcap"
    : game.source === "steam_store"
      ? "Steam"
      : "Catalog";
}

function storeGameTags(game) {
  const tagList = Array.isArray(game.tags) ? game.tags : [];
  const extras = [];
  if (game.drm) extras.push("DRM");
  if (game.nsfw) extras.push("NSFW");
  return [...tagList, ...extras].join(" · ");
}

function attachStoreActions(container, game) {
  container.appendChild(
    makeButton("Download", "primary", (event) => {
      event.stopPropagation();
      openStoreDownloadModal(game);
    })
  );
  container.appendChild(
    makeButton("Use in Add Game", "", (event) => {
      event.stopPropagation();
      prefillAddFromStore(game);
    })
  );
}

function renderStoreCard(game) {
  const card = document.createElement("article");
  card.className = "card store-card";
  card.dataset.appId = String(game.app_id);
  card.addEventListener("click", (event) => {
    if (!storeState.selectMode || event.target.closest("button")) return;
    toggleStoreSelection(game);
  });
  const cover = document.createElement("div");
  cover.className = "cover";
  attachStoreCover(cover, game);
  const badge = document.createElement("span");
  badge.className = "badge";
  badge.textContent = storeSourceBadge(game);
  cover.appendChild(badge);
  card.appendChild(cover);
  const body = document.createElement("div");
  body.className = "body";
  const name = document.createElement("div");
  name.className = "name";
  name.textContent = game.name || `App ${game.app_id}`;
  body.appendChild(name);
  const id = document.createElement("div");
  id.className = "id";
  id.textContent = `App ID ${game.app_id}${game.last_updated ? ` · ${game.last_updated}` : ""}`;
  body.appendChild(id);
  const tags = document.createElement("div");
  tags.className = "store-tags";
  tags.textContent = storeGameTags(game);
  body.appendChild(tags);
  const spacer = document.createElement("div");
  spacer.className = "path";
  body.appendChild(spacer);
  const actions = document.createElement("div");
  actions.className = "actions";
  attachStoreActions(actions, game);
  body.appendChild(actions);
  card.appendChild(body);
  return card;
}

function renderStoreListRow(game) {
  const row = document.createElement("article");
  row.className = "card store-card store-list-row";
  row.dataset.appId = String(game.app_id);
  row.addEventListener("click", (event) => {
    if (!storeState.selectMode || event.target.closest("button")) return;
    toggleStoreSelection(game);
  });
  const thumb = document.createElement("div");
  thumb.className = "store-list-thumb";
  attachStoreCover(thumb, game);
  row.appendChild(thumb);
  const info = document.createElement("div");
  info.className = "store-list-info";
  const name = document.createElement("div");
  name.className = "name";
  name.textContent = game.name || `App ${game.app_id}`;
  info.appendChild(name);
  const id = document.createElement("div");
  id.className = "id";
  id.textContent = `App ID ${game.app_id} · ${storeSourceBadge(game)}${game.last_updated ? ` · ${game.last_updated}` : ""}`;
  info.appendChild(id);
  const tags = document.createElement("div");
  tags.className = "store-tags";
  tags.textContent = storeGameTags(game);
  info.appendChild(tags);
  row.appendChild(info);
  const actions = document.createElement("div");
  actions.className = "store-list-actions";
  attachStoreActions(actions, game);
  row.appendChild(actions);
  return row;
}

function updateStoreSelectionUi() {
  const count = storeSelection.size;
  storeSelectCount.textContent = `${count} selected`;
  storeSelectMode.classList.toggle("active", storeState.selectMode);
  storeSelectBar.hidden = !storeState.selectMode;
  storeGrid.classList.toggle("store-list", storeState.viewMode === "list");
  storeViewGrid.classList.toggle("active", storeState.viewMode === "grid");
  storeViewList.classList.toggle("active", storeState.viewMode === "list");
  storeToggleImages.classList.toggle("active", storeState.imagesHidden);
  storeToggleImages.textContent = storeState.imagesHidden ? "Show images" : "Hide images";
  storeGrid.querySelectorAll(".store-card").forEach((card) => {
    const selected = storeSelection.has(card.dataset.appId);
    card.classList.toggle("selected", selected);
    let marker = card.querySelector(".store-select-marker");
    if (selected && !marker) {
      marker = document.createElement("span");
      marker.className = "store-select-marker";
      marker.textContent = "\u2713";
      card.appendChild(marker);
    } else if (!selected && marker) {
      marker.remove();
    }
  });
}

function toggleStoreSelection(game) {
  const appId = String(game.app_id);
  if (storeSelection.has(appId)) {
    storeSelection.delete(appId);
  } else {
    storeSelection.set(appId, { app_id: appId, name: game.name || "" });
  }
  updateStoreSelectionUi();
}

function handleStoreSelectMode() {
  storeState.selectMode = !storeState.selectMode;
  if (!storeState.selectMode) storeSelection.clear();
  updateStoreSelectionUi();
}

function handleStoreSelectAllPage() {
  for (const game of storeState.games) {
    const appId = String(game.app_id);
    storeSelection.set(appId, { app_id: appId, name: game.name || "" });
  }
  updateStoreSelectionUi();
}

function handleStoreSelectClear() {
  storeSelection.clear();
  updateStoreSelectionUi();
}

async function handleStoreQueueSelected() {
  if (!invoke) return;
  const entries = [...storeSelection.values()].map((entry) => ({
    app_id: String(entry.app_id),
    name: entry.name || "",
  }));
  if (!entries.length) {
    showToast("Select at least one game first.");
    return;
  }
  storeSelectDownload.disabled = true;
  try {
    const result = await invoke("queue_enqueue_many", {
      entries,
      source: storeSelectSource.value,
    });
    appendStoreLog(`[desktop] Queued ${result.added} game(s) from Store`);
    showToast(`Added ${result.added} game(s) to the download queue`);
    storeSelection.clear();
    storeState.selectMode = false;
    updateStoreSelectionUi();
    switchView("queue");
    await loadQueue();
  } catch (err) {
    appendStoreLog(`[error] ${err}`);
    showToast(`Queue failed: ${err}`);
  } finally {
    storeSelectDownload.disabled = false;
  }
}

function handleStoreViewMode(mode) {
  storeState.viewMode = mode;
  renderStore();
}

async function handleStoreToggleImages() {
  storeState.imagesHidden = !storeState.imagesHidden;
  if (invoke) {
    try {
      await invoke("set_setting", {
        key: "hide_store_images",
        value: storeState.imagesHidden ? "True" : "False",
      });
    } catch (err) {
      console.debug("save hide_store_images failed", err);
    }
  }
  renderStore();
}

async function handleStoreBlockNsfw() {
  storeState.blockNsfw = storeBlockNsfw.checked;
  storeState.page = 0;
  if (invoke) {
    try {
      await invoke("set_setting", {
        key: "store_block_nsfw",
        value: storeState.blockNsfw ? "True" : "False",
      });
    } catch (err) {
      console.debug("save store_block_nsfw failed", err);
    }
  }
  await loadStore();
}

function renderStore() {
  const totalPages = Math.max(1, Math.ceil(storeState.total / storeState.perPage));
  storePrev.disabled = storeState.page <= 0 || storeState.loading;
  storeNext.disabled = storeState.page + 1 >= totalPages || storeState.loading;
  storePageLabel.textContent = `Page ${storeState.page + 1} of ${totalPages} · ${storeState.total} result${storeState.total === 1 ? "" : "s"}`;
  const bits = [`${storeState.total} result${storeState.total === 1 ? "" : "s"}`];
  if (storeState.tag) bits.push(`Category: ${storeState.tag}`);
  bits.push(storeState.hasFallbackData ? "local catalog" : "no local catalog");
  bits.push(storeState.hasHubcap ? "Hubcap connected" : "Hubcap not connected");
  if (storeState.loading && !storeState.games.length) {
    storeSummary.textContent = "Loading store catalog...";
  } else if (storeState.loading) {
    storeSummary.textContent = `Searching store... · ${storeState.query || storeState.tag || "catalog"}`;
  } else {
    storeSummary.textContent = bits.join(" · ");
  }
  storeGrid.replaceChildren();
  storeGrid.setAttribute("aria-busy", storeState.loading ? "true" : "false");
  if (!storeState.games.length) {
    updateStoreSelectionUi();
    if (storeState.loading) {
      appendStoreSkeletons();
      return;
    }
    const empty = document.createElement("div");
    empty.className = "empty";
    if (!storeState.hasFallbackData && !storeState.hasHubcap) {
      empty.textContent =
        "Store catalog is empty. Click Refresh metadata to download games.json, or connect a Hubcap API key above.";
    } else if (storeState.query) {
      empty.textContent = `No games matched "${storeState.query}".`;
    } else if (storeState.tag) {
      empty.textContent = `No games found in the ${storeState.tag} category.`;
    } else {
      empty.textContent = "No games found in the store.";
    }
    storeGrid.appendChild(empty);
    return;
  }
  for (const game of storeState.games) {
    storeGrid.appendChild(
      storeState.viewMode === "list" ? renderStoreListRow(game) : renderStoreCard(game)
    );
  }
  updateStoreSelectionUi();
}

function currentStorePicks(appId) {
  const key = String(appId || "");
  let picks = storeCustomPicks.get(key);
  if (!picks) {
    picks = { depots: new Set(), files: new Map() };
    storeCustomPicks.set(key, picks);
  }
  return picks;
}

function populateStoreDownloadBranches(branches) {
  if (!storeDownloadBranch) return;
  const previous = storeDownloadBranch.value;
  storeDownloadBranch.replaceChildren();
  const fallback = document.createElement("option");
  fallback.value = "public";
  fallback.textContent = "public (default)";
  storeDownloadBranch.appendChild(fallback);
  for (const branch of Array.isArray(branches) ? branches : []) {
    if (!branch || !branch.name || branch.name === "public") continue;
    const option = document.createElement("option");
    option.value = branch.name;
    option.textContent = branch.description
      ? `${branch.name} - ${branch.description}`
      : branch.name;
    storeDownloadBranch.appendChild(option);
  }
  const keep = [...storeDownloadBranch.options].some((option) => option.value === previous);
  storeDownloadBranch.value = keep ? previous : "public";
}

async function loadStoreDownloadCrackBanner(game) {
  if (!storeDownloadCrackBanner) return;
  storeDownloadCrackBanner.hidden = true;
  if (storeDownloadCrackText) storeDownloadCrackText.textContent = "";
  if (!invoke || !game) return;
  const requested = String(game.app_id);
  try {
    const info = await invoke("crack_fix_info", {
      appId: requested,
      gameName: game.name || "",
    });
    if (!storeDownloadGame || storeDownloadGame.app_id !== requested) return;
    if (!info?.found) return;
    const matchesLatest = info.match_latest === true;
    if (storeDownloadCrackText) {
      storeDownloadCrackText.textContent = matchesLatest
        ? "Crack available for this game — it matches the latest build. Use Add to Library (Download through Steam, Fastest) to install it."
        : `Crack available for this game — it needs Build ID ${info.crack_buildid || "?"}. Use Download Older Version.`;
    }
    if (storeDownloadCrackOlder) {
      storeDownloadCrackOlder.hidden = matchesLatest;
      storeDownloadCrackOlder.dataset.appId = requested;
      storeDownloadCrackOlder.dataset.buildId = info.crack_buildid || "";
      storeDownloadCrackOlder.dataset.gameName = game.name || "";
    }
    const source = Array.isArray(info.source_crack) ? info.source_crack[0] || "" : "";
    if (storeDownloadCrackSource) {
      storeDownloadCrackSource.hidden = !source;
      storeDownloadCrackSource.dataset.url = source;
    }
    storeDownloadCrackBanner.hidden = false;
  } catch (err) {
    console.debug("crack banner lookup failed", err);
  }
}

function openOlderVersionForCrack(appId, buildId, gameName) {
  closeStoreDownloadModal();
  switchView("older");
  if (olderAppId) olderAppId.value = String(appId || "");
  if (olderBuildId) olderBuildId.value = String(buildId || "");
  if (olderGameName && gameName) olderGameName.value = String(gameName);
  showToast(`Pre-filled Older Version for App ${appId}`);
}

async function handleStoreCrackOlder() {
  if (!storeDownloadCrackOlder) return;
  const appId = storeDownloadCrackOlder.dataset.appId || "";
  const buildId = storeDownloadCrackOlder.dataset.buildId || "";
  const gameName = storeDownloadCrackOlder.dataset.gameName || "";
  if (!appId) return;
  openOlderVersionForCrack(appId, buildId, gameName);
}

async function handleStoreCrackSource() {
  if (!storeDownloadCrackSource) return;
  const url = storeDownloadCrackSource.dataset.url || "";
  if (!url) return;
  try {
    await invoke("open_external_url", { url });
  } catch (err) {
    showToast(`Could not open instructions: ${err}`);
  }
}

async function loadStoreDownloadBranches(appId, forceRefresh = false) {
  if (!invoke || !appId) return;
  const requested = String(appId);
  try {
    const branches = await invoke("store_game_branches", {
      appId: requested,
      forceRefresh,
    });
    if (!storeDownloadGame || storeDownloadGame.app_id !== requested) return;
    populateStoreDownloadBranches(branches || []);
    storeDownloadBranchesAppId = requested;
  } catch (err) {
    console.debug("store branch list failed", err);
  }
}

async function handleStoreRefreshBranches() {
  if (!invoke || !storeDownloadGame) return;
  if (storeDownloadRefreshBranches) storeDownloadRefreshBranches.disabled = true;
  try {
    await loadStoreDownloadBranches(storeDownloadGame.app_id, true);
    showToast("Branches refreshed");
  } finally {
    if (storeDownloadRefreshBranches) storeDownloadRefreshBranches.disabled = false;
  }
}

async function handleStoreRequestBranch() {
  if (!invoke || !storeDownloadGame) return;
  const branch = storeDownloadBranch ? storeDownloadBranch.value : "public";
  if (!branch || branch === "public") {
    showToast("Select a non-public branch first");
    return;
  }
  if (storeDownloadRequestBranch) storeDownloadRequestBranch.disabled = true;
  try {
    const message = await invoke("ryuu_request_branch", {
      appId: storeDownloadGame.app_id,
      branch,
    });
    const text = message || "Branch requested";
    appendStoreDownloadLog(`[ryuu] ${text}`);
    showToast(text);
  } catch (err) {
    showToast(`Branch request failed: ${err}`);
  } finally {
    if (storeDownloadRequestBranch) storeDownloadRequestBranch.disabled = false;
  }
}

function setStoreTargetOsOptions(platforms) {
  if (!storeDownloadTargetOs) return;
  const supported = (Array.isArray(platforms) ? platforms : []).filter(
    (value) => value === "windows" || value === "linux"
  );
  const allowed = new Set(["all", "custom"]);
  if (supported.length) {
    for (const platform of supported) allowed.add(platform);
  }
  const options = STORE_TARGET_OS_OPTIONS.filter(
    (option) => supported.length === 0 || allowed.has(option.value)
  );
  const current = storeDownloadTargetOs.value;
  storeDownloadTargetOs.replaceChildren();
  for (const option of options) {
    const item = document.createElement("option");
    item.value = option.value;
    item.textContent = option.label;
    storeDownloadTargetOs.appendChild(item);
  }
  if (options.some((option) => option.value === current)) {
    storeDownloadTargetOs.value = current;
  } else {
    const preferred = appPlatform === "linux" ? "linux" : "windows";
    if (supported.includes(preferred)) storeDownloadTargetOs.value = preferred;
    else if (supported[0]) storeDownloadTargetOs.value = supported[0];
    else if (options[0]) storeDownloadTargetOs.value = options[0].value;
  }
}

async function loadStoreDownloadPlatforms(game) {
  if (!invoke || !game) return;
  const requested = String(game.app_id);
  try {
    const platforms = await invoke("store_game_platforms", { appId: requested });
    if (!storeDownloadGame || storeDownloadGame.app_id !== requested) return;
    setStoreTargetOsOptions(platforms);
    updateStoreDownloadSummary();
  } catch (err) {
    console.debug("store platform lookup failed", err);
  }
}

function syncStoreDownloadSourceFields() {
  const source = storeDownloadSource.value;
  const ryuu = source === "ryuu";
  storeDownloadLocalField.hidden = source !== "local";
  storeDownloadManifestField.hidden = source !== "local";
  storeDownloadRyuuField.hidden = !ryuu;
  if (storeDownloadBranchField) storeDownloadBranchField.hidden = !ryuu;
  if (storeDownloadBranchActions) storeDownloadBranchActions.hidden = !ryuu;
  if (ryuu && storeDownloadGame && storeDownloadBranchesAppId !== storeDownloadGame.app_id) {
    loadStoreDownloadBranches(storeDownloadGame.app_id, false);
  }
}

function updateStoreDownloadSummary() {
  if (!storeDownloadGame) return;
  const target = storeDownloadTargetOs.value;
  const picks = currentStorePicks(storeDownloadGame.app_id);
  if (target === "custom") {
    let fileCount = 0;
    for (const [depot, files] of picks.files) {
      if (picks.depots.has(depot) && files.length) fileCount += 1;
    }
    storeDownloadDepotSummary.textContent = picks.depots.size
      ? `Custom: ${picks.depots.size} depot(s)${fileCount ? `, ${fileCount} file-filtered` : ""}`
      : "No depots selected — choose depots first.";
  } else {
    storeDownloadDepotSummary.textContent = `Target OS: ${target}`;
  }
}

function updateStoreDownloadButtons() {
  const running = storeDownloadRunning;
  storeDownloadLibrary.disabled = running;
  storeDownloadNative.disabled = running;
  storeDownloadPickDepots.disabled = running;
  storeDownloadStop.hidden = !running;
  storeDownloadStop.disabled = !running;
  storeDownloadClose.disabled = running;
  storeDownloadSource.disabled = running;
  storeDownloadTargetOs.disabled = running;
  storeDownloadDestination.disabled = running;
  storeDownloadUseCm.disabled = running;
}

function openStoreDownloadModal(game) {
  storeDownloadGame = {
    app_id: String(game.app_id),
    name: game.name || `App ${game.app_id}`,
  };
  storeDownloadTitle.textContent = `Download: ${storeDownloadGame.name} (${storeDownloadGame.app_id})`;
  storeDownloadSource.value = "freelua";
  storeDownloadLocalPath.value = "";
  storeDownloadManifestFolder.value = "";
  storeDownloadRyuuPremium.checked = false;
  storeDownloadBranchesAppId = "";
  populateStoreDownloadBranches([]);
  if (storeDownloadCrackBanner) storeDownloadCrackBanner.hidden = true;
  setStoreTargetOsOptions([]);
  storeDownloadTargetOs.value = appPlatform === "linux" ? "linux" : "windows";
  storeDownloadDestination.value = "";
  storeDownloadUseCm.checked = true;
  storeDownloadStatus.textContent = "Choose how to add or download this game.";
  storeDownloadProgressBar.style.width = "0%";
  storeDownloadLog.textContent = "Ready.";
  storeDownloadRunning = false;
  syncStoreDownloadSourceFields();
  updateStoreDownloadSummary();
  updateStoreDownloadButtons();
  storeDownloadModal.hidden = false;
  loadStoreDownloadCrackBanner(storeDownloadGame);
  loadStoreDownloadPlatforms(storeDownloadGame);
}

function closeStoreDownloadModal() {
  if (storeDownloadRunning) return;
  storeDownloadModal.hidden = true;
  storeDownloadGame = null;
}

function appendStoreDownloadLog(line) {
  const text = String(line ?? "");
  if (!text.trim()) return;
  const prefix =
    storeDownloadLog.textContent && !storeDownloadLog.textContent.endsWith("\n") ? "\n" : "";
  storeDownloadLog.textContent += prefix + text + "\n";
  storeDownloadLog.scrollTop = storeDownloadLog.scrollHeight;
  appendStoreLog(text);
}

function buildStoreDownloadSource() {
  const kind = storeDownloadSource.value;
  if (kind === "local") {
    const path = storeDownloadLocalPath.value.trim();
    if (!path) throw new Error("Select a local .lua or archive file first.");
    return { kind: "local", path };
  }
  if (kind === "freelua") return { kind: "freelua" };
  if (kind === "hubcap") return { kind: "hubcap", key: "" };
  if (kind === "depotbox") return { kind: "depotbox", key: "" };
  if (kind === "ryuu") {
    const branch = storeDownloadBranch ? storeDownloadBranch.value : "public";
    return {
      kind: "ryuu",
      key: "",
      premium: storeDownloadRyuuPremium.checked,
      branch: branch && branch !== "public" ? branch : null,
      file_type: null,
    };
  }
  throw new Error(`Unknown source: ${kind}`);
}

async function startStoreDownload(mode) {
  if (!invoke || !storeDownloadGame || storeDownloadRunning) return;
  let request;
  try {
    const source = buildStoreDownloadSource();
    const targetOs = storeDownloadTargetOs.value;
    const customDepots = [];
    const fileFilters = {};
    if (targetOs === "custom") {
      const picks = currentStorePicks(storeDownloadGame.app_id);
      for (const depot of picks.depots) customDepots.push(String(depot));
      if (!customDepots.length) {
        throw new Error("Tick at least one depot for a custom download.");
      }
      for (const [depot, files] of picks.files) {
        if (customDepots.includes(String(depot)) && files.length) {
          fileFilters[String(depot)] = files;
        }
      }
    }
    request = {
      app_id: storeDownloadGame.app_id,
      game_name: storeDownloadGame.name,
      source,
      mode,
      destination: storeDownloadDestination.value.trim() || null,
      target_os: targetOs,
      custom_depots: customDepots,
      file_filters: fileFilters,
      use_cm: storeDownloadUseCm.checked,
      manifest_folder:
        source.kind === "local" ? storeDownloadManifestFolder.value.trim() || null : null,
    };
  } catch (err) {
    showToast(err.message || String(err));
    return;
  }
  storeDownloadRunning = true;
  updateStoreDownloadButtons();
  storeDownloadProgressBar.style.width = "0%";
  storeDownloadStatus.textContent =
    mode === "library" ? "Adding game to Steam library..." : "Starting native download...";
  appendStoreDownloadLog(
    mode === "library"
      ? `[store] Registering ${storeDownloadGame.name} with Steam`
      : `[store] Starting native download for ${storeDownloadGame.name}`
  );
  try {
    const outcome = await invoke("store_download", { request });
    storeDownloadStatus.textContent = outcome.message || "Done";
    appendStoreDownloadLog(`[store] ${outcome.message || "Done"}`);
    if (mode === "native") storeDownloadProgressBar.style.width = "100%";
    showToast(outcome.message || "Done");
    await loadLibrary();
  } catch (err) {
    storeDownloadStatus.textContent = `Failed: ${err}`;
    appendStoreDownloadLog(`[error] ${err}`);
    showToast(`Store download failed: ${err}`);
  } finally {
    storeDownloadRunning = false;
    updateStoreDownloadButtons();
  }
}

async function handleStoreDownloadStop() {
  if (!invoke || !storeDownloadGame || !storeDownloadRunning) return;
  storeDownloadStop.disabled = true;
  storeDownloadStatus.textContent = "Cancelling download...";
  try {
    await invoke("cancel_download", { appId: storeDownloadGame.app_id });
  } catch (err) {
    appendStoreDownloadLog(`[error] ${err}`);
  }
}

function depotPickerChecked() {
  const boxes = [...depotPickerList.querySelectorAll(".depot-pick")];
  if (!boxes.length) return null;
  return new Set(boxes.filter((box) => box.checked).map((box) => box.value));
}

function renderDepotPickerRows() {
  const live = depotPickerChecked();
  const saved = currentStorePicks(storeDepotAppId).depots;
  const selected = live || saved;
  depotPickerList.replaceChildren();
  if (!storeDepotList.length) return;
  for (const depot of storeDepotList) {
    const row = document.createElement("div");
    row.className = "depot-row";
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.className = "depot-pick";
    checkbox.value = depot.id;
    checkbox.checked = selected.has(depot.id);
    row.appendChild(checkbox);
    const fileButton = document.createElement("button");
    fileButton.type = "button";
    fileButton.textContent = "Files";
    fileButton.title = "Pick which files to download";
    fileButton.addEventListener("click", () => openDepotFiles(depot.id, depot.name));
    row.appendChild(fileButton);
    const label = document.createElement("span");
    label.className = "depot-row-name";
    const files = currentStorePicks(storeDepotAppId).files.get(depot.id) || [];
    label.textContent = `${depot.name ? `${depot.name} (${depot.id})` : `Depot ${depot.id}`}${
      files.length ? ` (${files.length} selected)` : ""
    }`;
    row.appendChild(label);
    const os = document.createElement("span");
    os.className = "depot-row-meta";
    os.textContent = depot.oslist || "—";
    row.appendChild(os);
    const size = document.createElement("span");
    size.className = "depot-row-meta";
    size.textContent = depot.size ? formatBytes(depot.size) : "—";
    row.appendChild(size);
    depotPickerList.appendChild(row);
  }
}

async function openStoreDepotPicker(appId, gameName) {
  if (!invoke || !appId) {
    showToast("No App ID selected.");
    return;
  }
  storeDepotAppId = String(appId);
  storeDepotGameName = gameName || `App ${appId}`;
  depotPickerTitle.textContent = `Select Depots for ${storeDepotGameName}`;
  depotPickerLoading.hidden = false;
  depotPickerEmpty.hidden = true;
  depotPickerList.hidden = true;
  depotPickerList.replaceChildren();
  depotPickerOk.disabled = true;
  depotPickerModal.hidden = false;
  try {
    const result = await invoke("store_app_depots", { appId: storeDepotAppId });
    storeDepotList = result.depots || [];
    if (!storeDepotList.length) {
      depotPickerLoading.hidden = true;
      depotPickerEmpty.hidden = false;
      depotPickerEmpty.textContent = "Steam has no depot list for this App ID.";
      return;
    }
    renderDepotPickerRows();
    depotPickerLoading.hidden = true;
    depotPickerList.hidden = false;
    depotPickerOk.disabled = false;
  } catch (err) {
    depotPickerLoading.hidden = true;
    depotPickerEmpty.hidden = false;
    depotPickerEmpty.textContent = `Could not load depots: ${err}`;
  }
}

function handleDepotPickerOk() {
  const checked = depotPickerChecked();
  if (!checked || !checked.size) {
    showToast("Tick at least one depot.");
    return;
  }
  const picks = currentStorePicks(storeDepotAppId);
  picks.depots = checked;
  if (storeDownloadGame && String(storeDownloadGame.app_id) === String(storeDepotAppId)) {
    storeDownloadTargetOs.value = "custom";
    updateStoreDownloadSummary();
  }
  depotPickerModal.hidden = true;
}

function closeDepotPicker() {
  depotPickerModal.hidden = true;
}

function depotFilesUnder(node) {
  if (!node) return [];
  if (!node.children) return node.path ? [node.path] : [];
  const out = [];
  for (const child of node.children) out.push(...depotFilesUnder(child));
  return out;
}

function depotFileState(node, path, selected) {
  if (!node.children) return selected.has(node.path) ? "all" : "none";
  const files = depotFilesUnder(node);
  let count = 0;
  for (const file of files) if (selected.has(file)) count += 1;
  if (count === 0) return "none";
  return count === files.length ? "all" : "part";
}

function renderDepotFileNode(node, path, depth, container) {
  const isFolder = Boolean(node.children);
  const files = isFolder ? depotFilesUnder(node) : [node.path];
  const state = depotFileState(node, path, depotExplorerSelected);
  const row = document.createElement("div");
  row.className = "depot-file-row";
  row.style.paddingLeft = `${depth * 18}px`;
  const checkbox = document.createElement("input");
  checkbox.type = "checkbox";
  checkbox.checked = state === "all";
  checkbox.indeterminate = state === "part";
  row.appendChild(checkbox);
  const label = document.createElement("span");
  label.className = `depot-file-name${isFolder ? " folder" : ""}`;
  label.textContent = `${isFolder ? (node.open ? "\u25be " : "\u25b8 ") : "· "}${node.name}`;
  label.title = path;
  row.appendChild(label);
  const size = document.createElement("span");
  size.className = "depot-file-size";
  size.textContent = formatBytes(node.size || 0);
  row.appendChild(size);
  container.appendChild(row);
  checkbox.addEventListener("change", () => {
    depotExplorerDirty = true;
    for (const file of files) {
      if (checkbox.checked) depotExplorerSelected.add(file);
      else depotExplorerSelected.delete(file);
    }
    renderDepotFileTree();
  });
  if (isFolder) {
    label.addEventListener("click", () => {
      node.open = !node.open;
      renderDepotFileTree();
    });
    if (node.open) {
      for (const child of node.children) {
        const childPath = path ? `${path}/${child.name}` : child.name;
        renderDepotFileNode(child, childPath, depth + 1, container);
      }
    }
  }
}

function renderDepotFileTree() {
  depotFilesList.replaceChildren();
  if (!depotExplorerTree || !Array.isArray(depotExplorerTree.children)) return;
  for (const child of depotExplorerTree.children) {
    renderDepotFileNode(child, child.name, 0, depotFilesList);
  }
}

function collapseDepotSelection(node, path) {
  if (!node.children) return depotExplorerSelected.has(node.path) ? [node.path] : [];
  const files = depotFilesUnder(node);
  const allSelected = files.length > 0 && files.every((file) => depotExplorerSelected.has(file));
  if (allSelected || depotExplorerSelected.size === 0) {
    return path ? [path] : [];
  }
  const out = [];
  for (const child of node.children) {
    const childPath = path ? `${path}/${child.name}` : child.name;
    if (child.children) {
      out.push(...collapseDepotSelection(child, childPath));
    } else if (depotExplorerSelected.has(child.path)) {
      out.push(child.path);
    }
  }
  return out;
}

async function openDepotFiles(depotId, depotName) {
  if (!invoke) return;
  depotExplorerAppId = storeDepotAppId;
  depotExplorerDepotId = String(depotId);
  depotExplorerTree = null;
  depotExplorerSelected = new Set();
  depotExplorerDirty = false;
  depotFilesTitle.textContent = `Files in depot ${depotId}${depotName ? ` - ${depotName}` : ""}`;
  depotFilesEmpty.hidden = true;
  depotFilesList.hidden = true;
  depotFilesLoading.hidden = false;
  depotFilesOk.disabled = true;
  depotFilesModal.hidden = false;
  const luaPath =
    storeDownloadSource.value === "local" ? storeDownloadLocalPath.value.trim() : "";
  try {
    const result = await invoke("store_depot_filetree", {
      appId: depotExplorerAppId,
      depotId: depotExplorerDepotId,
      luaPath,
    });
    depotFilesLoading.hidden = true;
    if (!result.ok) {
      depotFilesEmpty.textContent = result.error || "Could not read this depot.";
      depotFilesEmpty.hidden = false;
      return;
    }
    depotExplorerTree = result.tree;
    const allFiles = depotFilesUnder(depotExplorerTree);
    if (!allFiles.length) {
      depotFilesEmpty.textContent = "This depot is empty.";
      depotFilesEmpty.hidden = false;
      return;
    }
    const saved = currentStorePicks(depotExplorerAppId).files.get(depotExplorerDepotId);
    depotExplorerSelected = Array.isArray(saved) && saved.length
      ? new Set(saved.filter((file) => allFiles.includes(file)))
      : new Set(allFiles);
    depotFilesList.hidden = false;
    depotFilesOk.disabled = false;
    renderDepotFileTree();
  } catch (err) {
    depotFilesLoading.hidden = true;
    depotFilesEmpty.textContent = `Could not read this depot: ${err}`;
    depotFilesEmpty.hidden = false;
  }
}

function handleDepotFilesDeselect() {
  if (!depotExplorerTree) return;
  depotExplorerSelected.clear();
  depotExplorerDirty = true;
  renderDepotFileTree();
}

function handleDepotFilesOk() {
  if (!depotExplorerTree) return;
  const picks = currentStorePicks(depotExplorerAppId);
  const allFiles = depotFilesUnder(depotExplorerTree);
  let chosen = [];
  if (depotExplorerSelected.size > 0 && depotExplorerSelected.size < allFiles.length) {
    chosen = collapseDepotSelection(depotExplorerTree, "");
  }
  picks.files.set(depotExplorerDepotId, chosen);
  if (depotExplorerDirty || chosen.length) picks.depots.add(depotExplorerDepotId);
  if (storeDownloadGame && String(storeDownloadGame.app_id) === String(depotExplorerAppId)) {
    storeDownloadTargetOs.value = "custom";
  }
  depotFilesModal.hidden = true;
  renderDepotPickerRows();
  updateStoreDownloadSummary();
}

function closeDepotFiles() {
  depotFilesModal.hidden = true;
  depotExplorerTree = null;
}

async function loadStoreSettings() {
  if (!invoke) return;
  try {
    const [hideRaw, blockRaw] = await Promise.all([
      invoke("get_setting", { key: "hide_store_images" }),
      invoke("get_setting", { key: "store_block_nsfw" }),
    ]);
    storeState.imagesHidden = /^true$/i.test(String(hideRaw || "").trim());
    if (String(blockRaw || "").trim() !== "") {
      storeState.blockNsfw = !/^false$/i.test(String(blockRaw || "").trim());
      storeBlockNsfw.checked = storeState.blockNsfw;
    }
  } catch (err) {
    console.debug("store settings load failed", err);
  }
}

async function loadStore() {
  if (!invoke) {
    storeSummary.textContent = "Tauri runtime unavailable";
    return;
  }
  if (storeState.loading) return;
  storeState.loading = true;
  renderStore();
  const request = {
    query: storeState.query,
    sort_by: storeState.sortBy,
    offset: storeState.page * storeState.perPage,
    per_page: storeState.perPage,
    block_nsfw: storeState.blockNsfw,
    tag: storeState.tag,
  };
  const hadFallback = storeState.hasFallbackData;
  try {
    const page = await invoke("store_browse", { request });
    storeState.games = page.games || [];
    storeState.total = Number(page.total || 0);
    storeState.hasFallbackData = Boolean(page.has_fallback_data);
    storeState.hasHubcap = Boolean(page.has_hubcap);
    if (storeState.hasFallbackData && !hadFallback) {
      try {
        const status = await invoke("store_status");
        renderStoreStatus(status);
      } catch (statusErr) {
        console.debug("store status refresh failed", statusErr);
      }
    }
    storeState.loaded = true;
    storeState.error = "";
  } catch (err) {
    appendStoreLog(`[error] ${err}`);
    storeState.error = String(err);
    if (!storeState.loaded) {
      storeState.games = [];
      storeState.total = 0;
    }
  } finally {
    storeState.loading = false;
    renderStore();
    if (storeState.error) {
      storeSummary.textContent = `Store load failed: ${storeState.error}`;
    }
  }
}

async function loadStoreStatus() {
  if (!invoke) return;
  try {
    const status = await invoke("store_status");
    renderStoreStatus(status);
    storeState.hasFallbackData = Boolean(status.has_fallback_data);
    storeState.hasHubcap = Boolean(status.has_hubcap);
  } catch (err) {
    storeStatus.textContent = `Status failed: ${err}`;
  }
}

function initStoreView() {
  syncStoreDownloadSourceFields();
  updateStoreSelectionUi();
  renderStore();
  loadStoreStatus();
  loadProviderCacheStatus();
  loadStoreSettings().then(() => {
    if (!storeState.loaded) loadStore();
    else renderStore();
  });
}

async function handleStoreSearch() {
  storeState.query = storeQuery.value.trim();
  storeState.sortBy = storeSort.value;
  storeState.blockNsfw = storeBlockNsfw.checked;
  storeState.page = 0;
  await loadStore();
}

async function handleStoreCategory(tag) {
  storeState.tag = tag;
  storeState.query = "";
  storeQuery.value = "";
  storeState.page = 0;
  storeCategories.querySelectorAll(".category-chip").forEach((chip) => {
    chip.classList.toggle("active", (chip.dataset.tag || "") === tag);
  });
  await loadStore();
}

async function handleStoreRefreshMetadata() {
  if (!invoke) return;
  storeRefreshMetadata.disabled = true;
  appendStoreLog("[desktop] Refreshing store metadata...");
  try {
    const status = await invoke("store_refresh_metadata");
    renderStoreStatus(status);
    storeState.hasFallbackData = Boolean(status.has_fallback_data);
    storeState.hasHubcap = Boolean(status.has_hubcap);
    appendStoreLog("[desktop] Metadata refresh finished");
    showToast("Store metadata refreshed");
    storeState.page = 0;
    await loadStore();
  } catch (err) {
    appendStoreLog(`[error] ${err}`);
    showToast(`Metadata refresh failed: ${err}`);
  } finally {
    storeRefreshMetadata.disabled = false;
  }
}

async function handleStoreConnect() {
  if (!invoke) return;
  const key = storeKey.value.trim();
  if (!key) {
    showToast("Enter a Hubcap API key first");
    return;
  }
  storeConnect.disabled = true;
  try {
    const status = await invoke("store_connect", { key });
    renderStoreStatus(status);
    storeKey.value = "";
    storeState.hasHubcap = Boolean(status.has_hubcap);
    showToast("Hubcap connected");
    storeState.page = 0;
    await loadStore();
  } catch (err) {
    appendStoreLog(`[error] ${err}`);
    showToast(`Hubcap connect failed: ${err}`);
  } finally {
    storeConnect.disabled = false;
  }
}

async function handleStoreDisconnect() {
  if (!invoke) return;
  try {
    const status = await invoke("store_disconnect");
    renderStoreStatus(status);
    storeState.hasHubcap = Boolean(status.has_hubcap);
    showToast("Hubcap disconnected");
    await loadStore();
  } catch (err) {
    appendStoreLog(`[error] ${err}`);
    showToast(`Disconnect failed: ${err}`);
  }
}

function handleStorePage(delta) {
  const totalPages = Math.max(1, Math.ceil(storeState.total / storeState.perPage));
  const next = Math.max(0, Math.min(totalPages - 1, storeState.page + delta));
  if (next === storeState.page) return;
  storeState.page = next;
  loadStore();
}

async function initStoreEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("store-log", (event) => {
    appendStoreLog(event.payload);
  });
  await window.__TAURI__.event.listen("store-download-log", (event) => {
    appendStoreDownloadLog(event.payload);
  });
  await window.__TAURI__.event.listen("store-download-progress", (event) => {
    const payload = event.payload || {};
    if (!storeDownloadGame || String(payload.app_id) !== String(storeDownloadGame.app_id)) {
      return;
    }
    const percent = Math.max(0, Math.min(100, Number(payload.percent || 0)));
    storeDownloadProgressBar.style.width = `${percent}%`;
    storeDownloadStatus.textContent = `Downloading depot ${payload.depot_id} (${percent}%)`;
  });
}

function appendOlderLog(line) {
  const text = String(line ?? "");
  const prefix = olderLog.textContent && !olderLog.textContent.endsWith("\n") ? "\n" : "";
  olderLog.textContent += prefix + text + "\n";
  olderLog.scrollTop = olderLog.scrollHeight;
  recordGlobalLog(text, "downgrade");
}

function populateOlderGames() {
  const previous = olderGameSelect.value;
  olderGameSelect.replaceChildren();
  const manual = document.createElement("option");
  manual.value = "";
  manual.textContent = "Manual entry";
  olderGameSelect.appendChild(manual);
  for (const game of games) {
    const option = document.createElement("option");
    option.value = String(game.app_id);
    option.textContent = `${game.name || `App ${game.app_id}`} (${game.app_id})`;
    option.dataset.name = game.name || "";
    option.dataset.path = game.path || "";
    olderGameSelect.appendChild(option);
  }
  if (previous && [...olderGameSelect.options].some((option) => option.value === previous)) {
    olderGameSelect.value = previous;
  }
}

function libraryPathFromGameDir(dir) {
  const normalized = String(dir || "").replace(/\\/g, "/");
  const index = normalized.toLowerCase().indexOf("/steamapps/");
  if (index >= 0) return normalized.slice(0, index);
  return "";
}

function renderOlderResult(result) {
  olderResult.replaceChildren();
  olderResult.hidden = false;
  const name = document.createElement("div");
  name.className = "queue-name";
  name.textContent = result.status || "Done";
  olderResult.appendChild(name);
  const pinned = Object.entries(result.pinned || {});
  const meta = document.createElement("div");
  meta.className = "queue-meta";
  meta.textContent = `${pinned.length} pinned depot${pinned.length === 1 ? "" : "s"} · removed ${result.removed || 0} line${result.removed === 1 ? "" : "s"} · ${result.manifest_count || 0} manifest${result.manifest_count === 1 ? "" : "s"} · ACF ${result.acf_applied ? "updated" : "queued"} · content ${result.content_ok ? "ok" : "failed"}`;
  olderResult.appendChild(meta);
  if (pinned.length) {
    const list = document.createElement("div");
    list.className = "queue-meta";
    list.textContent = `Pinned: ${pinned.map(([depot, gid]) => `${depot} → ${gid}`).join(", ")}`;
    olderResult.appendChild(list);
  }
}

function parseOlderManifestOverrides(raw) {
  const overrides = {};
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const parts = trimmed.split(/[=,\s]+/).filter(Boolean);
    if (parts.length < 2 || !/^\d+$/.test(parts[0]) || !/^\d+$/.test(parts[1])) {
      throw new Error(`Invalid manifest override line: ${trimmed}`);
    }
    overrides[parts[0]] = parts[1];
  }
  return overrides;
}

async function handleOlderImportHtml() {
  if (!invoke) return;
  const path = olderHtmlPath.value.trim();
  if (!path) {
    showToast("Enter the path to a saved SteamDB depot HTML file");
    return;
  }
  olderImportHtml.disabled = true;
  try {
    const overrides = await invoke("older_import_html", { path });
    const entries = Object.entries(overrides || {}).sort(([a], [b]) => Number(a) - Number(b));
    olderManifests.value = entries.map(([depot, manifest]) => `${depot}=${manifest}`).join("\n");
    appendOlderLog(`[desktop] Imported ${entries.length} manifest override(s) from HTML`);
    showToast(`Imported ${entries.length} manifest override(s)`);
  } catch (err) {
    appendOlderLog(`[error] ${err}`);
    showToast(`HTML import failed: ${err}`);
  } finally {
    olderImportHtml.disabled = false;
  }
}

async function handleOlderSubmit() {
  if (!invoke || olderRunning) return;
  if (!requireSetupReady()) return;
  const appId = olderAppId.value.trim();
  const buildId = olderBuildId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  if (!/^\d+$/.test(buildId)) {
    showToast("Build ID must be numeric");
    return;
  }
  let manifestOverrides;
  try {
    manifestOverrides = parseOlderManifestOverrides(olderManifests.value);
  } catch (err) {
    showToast(String(err.message || err));
    return;
  }
  const request = {
    app_id: appId,
    build_id: buildId,
    game_name: olderGameName.value.trim() || null,
    library_path: olderLibraryPath.value.trim() || null,
    download_content: olderDownloadContent.checked,
    use_cm: olderUseCm.checked,
    write_acf: olderWriteAcf.checked,
    manifest_overrides: manifestOverrides,
  };
  olderRunning = true;
  olderSubmit.disabled = true;
  olderResult.hidden = true;
  olderStatus.textContent = `Running older-version downgrade for build ${buildId}...`;
  appendOlderLog(`[desktop] Downgrading app ${appId} to build ${buildId}`);
  try {
    const result = await invoke("older_version", { request });
    appendOlderLog(`[desktop] ${result.status}`);
    olderStatus.textContent = result.status;
    renderOlderResult(result);
    showToast(result.content_ok ? `Build ${result.build_id} pinned` : `Build ${result.build_id} pinned; content download failed`);
    await loadLibrary();
  } catch (err) {
    appendOlderLog(`[error] ${err}`);
    olderStatus.textContent = "Older-version downgrade failed";
    showToast(`Older-version downgrade failed: ${err}`);
  } finally {
    olderRunning = false;
    olderSubmit.disabled = false;
  }
}

async function handleOlderUnlock() {
  if (!invoke || olderRunning) return;
  const appId = olderAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("Enter a numeric App ID first");
    return;
  }
  if (olderUnlock) olderUnlock.disabled = true;
  olderStatus.textContent = `Unlocking updates for App ${appId}...`;
  appendOlderLog(`[desktop] Unlocking updates for app ${appId}`);
  try {
    const result = await invoke("let_updates_add_game", { appId });
    if (!result.ok) {
      const detail = (result.errors && result.errors[0]) || "Could not unlock updates.";
      appendOlderLog(`[error] ${detail}`);
      olderStatus.textContent = detail;
      showToast(detail);
      return;
    }
    const message = "Updates unlocked. Steam will download the latest build.";
    appendOlderLog(`[desktop] ${message}`);
    olderStatus.textContent = message;
    showToast(message);
  } catch (err) {
    appendOlderLog(`[error] ${err}`);
    olderStatus.textContent = "Unlock updates failed";
    showToast(`Unlock updates failed: ${err}`);
  } finally {
    if (olderUnlock) olderUnlock.disabled = false;
  }
}

async function handleOlderOpenSteamdb() {
  const appId = olderAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("Enter a numeric App ID first");
    return;
  }
  try {
    await invoke("open_older_version_steamdb", { appId });
  } catch (err) {
    showToast(`Could not open SteamDB: ${err}`);
  }
}

async function initOlderEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("older-version-log", (event) => {
    appendOlderLog(event.payload);
  });
}

function appendCloudLog(line) {
  const text = String(line ?? "");
  const prefix = cloudLog.textContent && !cloudLog.textContent.endsWith("\n") ? "\n" : "";
  cloudLog.textContent += prefix + text + "\n";
  cloudLog.scrollTop = cloudLog.scrollHeight;
  recordGlobalLog(text, "cloud-saves");
}

function renderCloudStatus(status) {
  const data = status || {};
  cloudStatus.textContent = `Steam: ${data.steam_path || "(not set)"} · Backup root: ${data.backup_root || "(not set)"}`;
  if (data.backup_root && !cloudBackupRoot.value.trim()) {
    cloudBackupRoot.value = data.backup_root;
  }
  renderCloudDriveStatus(data.drive || {});
}

function renderCloudDriveStatus(status) {
  cloudDriveConnected = Boolean(status.connected);
  if (status.connected) {
    cloudDriveStatus.textContent = "Drive: connected";
  } else if (status.configured) {
    cloudDriveStatus.textContent = "Drive: not connected";
  } else {
    cloudDriveStatus.textContent = "Drive: OAuth client missing";
  }
  cloudDriveConnect.disabled = cloudBusy || cloudDriveConnected;
  cloudDriveDisconnect.disabled = cloudBusy || !cloudDriveConnected;
}

async function loadCloudStatus() {
  if (!invoke) return;
  try {
    const status = await invoke("cloud_status");
    renderCloudStatus(status);
    if (!cloudBusy) syncCloudProviderFields();
  } catch (err) {
    cloudStatus.textContent = `Status failed: ${err}`;
  }
}

async function loadCloudProviderSettings() {
  if (!invoke || cloudSettingsLoaded) return;
  cloudSettingsLoaded = true;
  try {
    const provider = await invoke("get_setting", { key: "cloud_provider" });
    if (provider && ["local", "rclone", "gdrive_api"].includes(provider)) {
      cloudProvider.value = provider;
    }
    const exe = await invoke("get_setting", { key: "cloud_rclone_exe" });
    if (exe && cloudRcloneExe) cloudRcloneExe.value = exe;
    const remote = await invoke("get_setting", { key: "cloud_rclone_remote" });
    const localDest = await invoke("get_setting", { key: "cloud_local_backup_dest" });
    cloudProviderRoots.rclone = remote || "";
    cloudProviderRoots.local = localDest || "";
    cloudProviderRoots.gdrive_api = "";
    cloudActiveProvider = cloudProvider.value;
    if (cloudBackupRoot) {
      cloudBackupRoot.value =
        cloudActiveProvider === "rclone"
          ? cloudProviderRoots.rclone
          : cloudActiveProvider === "local"
            ? cloudProviderRoots.local
            : "";
    }
    const steam32 = await invoke("get_setting", { key: "steam32_id" });
    if (steam32 && cloudSteam32) cloudSteam32.value = steam32;
  } catch (err) {
    appendCloudLog(`[settings] ${err}`);
  }
}

function renderCloudBackupProgress(progress) {
  if (!cloudBackupProgress) return;
  const data = progress || {};
  const done = Number(data.done || 0);
  const total = Number(data.total || 0);
  const succeeded = Number(data.succeeded || 0);
  const failed = Number(data.failed || 0);
  const percent = Math.max(0, Math.min(100, Number(data.percent || 0)));
  cloudBackupProgress.hidden = false;
  if (cloudBackupProgressLabel) {
    cloudBackupProgressLabel.textContent = data.current_label || "Backing up...";
  }
  if (cloudBackupProgressCount) cloudBackupProgressCount.textContent = `${done} / ${total}`;
  if (cloudBackupProgressFill) cloudBackupProgressFill.style.width = `${percent}%`;
  if (cloudBackupProgressOk) cloudBackupProgressOk.textContent = `✓ ${succeeded} done`;
  if (cloudBackupProgressFail) cloudBackupProgressFail.textContent = `✗ ${failed} failed`;
}

async function loadCloudAccounts() {
  if (!invoke) return;
  const previous = cloudAccount.value;
  try {
    const accounts = await invoke("cloud_accounts");
    cloudAccount.replaceChildren();
    if (!accounts.length) {
      const option = document.createElement("option");
      option.value = "";
      option.textContent = "No Steam accounts found";
      cloudAccount.appendChild(option);
      return;
    }
    for (const account of accounts) {
      const option = document.createElement("option");
      option.value = account.steam32_id;
      option.textContent = `${account.label} (${account.steam32_id})`;
      cloudAccount.appendChild(option);
    }
    if (previous && accounts.some((account) => account.steam32_id === previous)) {
      cloudAccount.value = previous;
    }
    if (!cloudSteam32.value.trim() && cloudAccount.value) {
      cloudSteam32.value = cloudAccount.value;
    }
  } catch (err) {
    cloudLog.textContent += `[error] ${err}\n`;
  }
}

function renderCloudLocations() {
  cloudLocationsList.replaceChildren();
  if (!cloudEntries.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = "No save folders found. Try scanning again, or add a custom save path above.";
    cloudLocationsList.appendChild(empty);
    return;
  }
  cloudEntries.forEach((entry, index) => {
    const row = document.createElement("div");
    row.className = "queue-row";
    const main = document.createElement("div");
    main.className = "cloud-entry-main";
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.checked = true;
    checkbox.dataset.cloudIndex = String(index);
    main.appendChild(checkbox);
    const name = document.createElement("span");
    name.className = "queue-name";
    name.textContent = entry.label || entry.game_name || entry.source_path || `Entry ${index + 1}`;
    main.appendChild(name);
    const meta = document.createElement("span");
    meta.className = "queue-meta";
    const appText = entry.app_id != null && entry.app_id !== "" ? `App ${entry.app_id} · ` : "";
    meta.textContent = `${appText}${entry.file_count || 0} file${entry.file_count === 1 ? "" : "s"}`;
    main.appendChild(meta);
    row.appendChild(main);
    const sources = Array.isArray(entry.sources) ? entry.sources : [];
    if (sources.length) {
      const list = document.createElement("div");
      list.className = "cloud-source-list";
      list.textContent = sources
        .map((source) => `${source.location || source.kind || "Save"}: ${source.source_path || ""}`)
        .join("\n");
      row.appendChild(list);
    }
    cloudLocationsList.appendChild(row);
  });
}

async function scanCloudLocations() {
  if (!invoke || cloudBusy) return;
  cloudBusy = true;
  renderCloudDriveStatus({ connected: cloudDriveConnected, configured: true });
  try {
    const account = cloudSteam32.value.trim() || cloudAccount.value.trim();
    cloudEntries = (await invoke("cloud_scan_locations", { steam32Id: account })) || [];
    renderCloudLocations();
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Scan failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
}

function selectedCloudEntries() {
  const checked = cloudLocationsList.querySelectorAll('input[type="checkbox"]:checked');
  return [...checked]
    .map((checkbox) => cloudEntries[Number(checkbox.dataset.cloudIndex)])
    .filter(Boolean);
}

async function handleCloudBackup() {
  if (!invoke || cloudBusy) return;
  const entries = selectedCloudEntries();
  if (!entries.length) {
    showToast("Select at least one save location first");
    return;
  }
  cloudBusy = true;
  const provider = cloudProvider.value;
  const total = entries.length;
  let refreshBackups = false;
  if (cloudBackupProgress) cloudBackupProgress.hidden = false;
  renderCloudBackupProgress({
    done: 0,
    total,
    percent: 0,
    current_label: "Starting backup...",
    succeeded: 0,
    failed: 0,
  });
  try {
    const result = await invoke("cloud_backup_locations", {
      entries,
      provider,
      destPath: cloudBackupRoot.value.trim(),
      rcloneExe: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
    });
    renderCloudBackupProgress({
      done: total,
      total,
      percent: 100,
      current_label: result.message,
      succeeded: result.succeeded,
      failed: result.failed,
    });
    appendCloudLog(`[desktop] ${result.message}`);
    showToast(result.message);
    refreshBackups = true;
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Backup failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
  if (refreshBackups) await scanCloudBackups();
}

function renderCloudBackups(locations) {
  cloudBackupsList.replaceChildren();
  cloudBackupGames = [];
  const entries = locations && typeof locations === "object" ? Object.entries(locations) : [];
  if (!entries.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = "No backups found for this provider/root.";
    cloudBackupsList.appendChild(empty);
    return;
  }
  for (const [locationName, location] of entries) {
    const games = Array.isArray(location?.games) ? location.games : [];
    if (!games.length) continue;
    const header = document.createElement("div");
    header.className = "cloud-source-list";
    header.textContent = `${locationName}${location.folder_path ? ` · ${location.folder_path}` : ""}`;
    cloudBackupsList.appendChild(header);
    for (const game of games) {
      const index = cloudBackupGames.length;
      cloudBackupGames.push(game);
      const row = document.createElement("div");
      row.className = "queue-row";
      const top = document.createElement("div");
      top.className = "queue-row-top";
      const name = document.createElement("span");
      name.className = "queue-name";
      name.textContent = game.game_name || game.folder_name || game.label || "Save backup";
      top.appendChild(name);
      const app = document.createElement("span");
      app.className = "queue-appid";
      app.textContent = game.app_id != null && game.app_id !== "" ? `App ${game.app_id}` : "Custom";
      top.appendChild(app);
      const actions = document.createElement("div");
      actions.className = "queue-actions";
      actions.style.marginLeft = "auto";
      actions.appendChild(
        makeButton("Restore", "primary", () => handleCloudRestore(index))
      );
      top.appendChild(actions);
      row.appendChild(top);
      const meta = document.createElement("div");
      meta.className = "queue-meta";
      const sourceCount = Array.isArray(game.sources) ? game.sources.length : 0;
      meta.textContent = `${sourceCount} source${sourceCount === 1 ? "" : "s"}${game.backed_up_at ? ` · ${game.backed_up_at}` : ""}`;
      row.appendChild(meta);
      cloudBackupsList.appendChild(row);
    }
  }
  if (!cloudBackupGames.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = "No backups found for this provider/root.";
    cloudBackupsList.appendChild(empty);
  }
}

async function scanCloudBackups() {
  if (!invoke || cloudBusy) return;
  cloudBusy = true;
  try {
    const locations = await invoke("cloud_scan_backup_root", {
      provider: cloudProvider.value,
      backupRoot: cloudBackupRoot.value.trim(),
      rcloneExe: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
    });
    renderCloudBackups(locations || {});
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Backup scan failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
}

async function handleCloudRestore(index) {
  if (!invoke || cloudBusy) return;
  const game = cloudBackupGames[index];
  if (!game) return;
  const label = game.game_name || game.label || game.folder_name || "this game";
  if (!window.confirm(`Restore saves for ${label}? A safety copy of current saves is kept.`)) {
    return;
  }
  cloudBusy = true;
  try {
    const result = await invoke("cloud_restore_entry", {
      entry: game,
      provider: cloudProvider.value,
      rcloneExe: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
    });
    const message = result?.message || (result?.ok ? "Restore complete" : "Restore failed");
    appendCloudLog(`[desktop] ${message}`);
    showToast(message);
    if (result?.ok) await scanCloudLocations();
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Restore failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
}

async function handleCloudDriveConnect() {
  if (!invoke || cloudBusy) return;
  cloudBusy = true;
  cloudDriveConnect.disabled = true;
  appendCloudLog("[desktop] Starting Google Drive authorization...");
  try {
    const status = await invoke("cloud_drive_authorize");
    renderCloudDriveStatus(status || {});
    showToast(status?.connected ? "Google Drive connected" : "Google Drive not connected");
    if (status?.connected) await scanCloudBackups();
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Google Drive connect failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
}

async function handleCloudDriveDisconnect() {
  if (!invoke || cloudBusy) return;
  cloudBusy = true;
  try {
    const status = await invoke("cloud_drive_disconnect");
    renderCloudDriveStatus(status || {});
    appendCloudLog("[desktop] Google Drive disconnected");
    showToast("Google Drive disconnected");
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Disconnect failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
}

async function handleCloudCustomPath(clear) {
  if (!invoke || cloudBusy) return;
  const appId = cloudCustomApp.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("Custom save path App ID must be numeric");
    return;
  }
  const path = clear ? "" : cloudCustomPath.value.trim();
  if (!clear && !path) {
    showToast("Enter a save folder path first");
    return;
  }
  cloudBusy = true;
  try {
    await invoke("cloud_set_custom_path", { appId, path });
    appendCloudLog(`[desktop] ${clear ? "Cleared" : "Saved"} custom save path for app ${appId}`);
    if (clear) cloudCustomPath.value = "";
    showToast(clear ? "Custom save path cleared" : "Custom save path saved");
    await scanCloudLocations();
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Custom path failed: ${err}`);
  } finally {
    cloudBusy = false;
    await loadCloudStatus();
  }
}

function syncCloudProviderFields() {
  const provider = cloudProvider.value;
  if (provider === "rclone") {
    cloudBackupRoot.placeholder = "remote:SteaMidra/Saves";
  } else if (provider === "gdrive_api") {
    cloudBackupRoot.placeholder = "Google Drive root (managed by API)";
  } else {
    cloudBackupRoot.placeholder = "Local backup folder";
  }
  if (cloudRclonePanel) cloudRclonePanel.hidden = provider !== "rclone";
  if (cloudBackupRoot) cloudBackupRoot.disabled = cloudBusy || provider === "gdrive_api";
  const backupRootBrowse = document.querySelector('[data-picker-for="cloud-backup-root"]');
  if (backupRootBrowse) backupRootBrowse.disabled = cloudBusy || provider !== "local";
  if (cloudRcloneList) cloudRcloneList.disabled = cloudBusy || provider !== "rclone";
  if (cloudRcloneTest) cloudRcloneTest.disabled = cloudBusy || provider !== "rclone";
  if (cloudRcloneConfig) cloudRcloneConfig.disabled = cloudBusy || provider !== "rclone";
  const exeBrowse = document.querySelector('[data-picker-for="cloud-rclone-exe"]');
  if (exeBrowse) exeBrowse.disabled = cloudBusy || provider !== "rclone";
  if (cloudBackupSelected) {
    cloudBackupSelected.textContent =
      provider === "rclone"
        ? "Upload via rclone"
        : provider === "gdrive_api"
          ? "Backup via Google Drive"
          : "Backup selected";
  }
  if (provider === "rclone") {
    cloudRcloneStatus.textContent =
      cloudRcloneStatus.textContent === "rclone: select the rclone remote provider."
        ? "rclone: enter remote:path (for example dropbox:SteaMidra/Saves)"
        : cloudRcloneStatus.textContent;
  } else {
    cloudRcloneStatus.textContent = "rclone: select the rclone remote provider.";
  }
}

async function handleCloudSaveSteam32() {
  if (!invoke) return;
  const value = cloudSteam32.value.trim();
  if (!/^\d+$/.test(value)) {
    showToast("Enter a numeric Steam32 ID");
    return;
  }
  try {
    await invoke("set_setting", { key: "steam32_id", value });
    showToast("Steam32 ID saved");
  } catch (err) {
    showToast(`Save failed: ${err}`);
  }
}

async function handleCloudSaveProvider() {
  if (!invoke) return;
  const provider = cloudProvider.value;
  cloudProviderSave.disabled = true;
  try {
    await invoke("set_setting", { key: "cloud_provider", value: provider });
    cloudActiveProvider = provider;
    if (provider === "rclone") {
      cloudProviderRoots.rclone = cloudBackupRoot.value.trim();
      await invoke("set_setting", {
        key: "cloud_rclone_exe",
        value: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
      });
      await invoke("set_setting", {
        key: "cloud_rclone_remote",
        value: cloudProviderRoots.rclone,
      });
    } else if (provider === "local") {
      cloudProviderRoots.local = cloudBackupRoot.value.trim();
      await invoke("set_setting", {
        key: "cloud_local_backup_dest",
        value: cloudProviderRoots.local,
      });
    }
    showToast("Provider config saved");
  } catch (err) {
    showToast(`Save provider failed: ${err}`);
  } finally {
    cloudProviderSave.disabled = false;
  }
}

async function handleCloudRcloneList() {
  if (!invoke || cloudBusy) return;
  cloudBusy = true;
  syncCloudProviderFields();
  try {
    const result = await invoke("cloud_rclone_list_remotes", {
      rcloneExe: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
    });
    cloudRcloneRemotes.replaceChildren();
    if (!result.ok) {
      cloudRcloneStatus.textContent = `rclone: ${result.error || "list failed"}`;
      appendCloudLog(`[rclone] ${result.error || "list failed"}`);
      showToast(`rclone: ${result.error || "list failed"}`);
      return;
    }
    for (const remote of result.remotes || []) {
      const option = document.createElement("option");
      option.value = `${remote}SteaMidraBackups`;
      option.label = remote;
      cloudRcloneRemotes.appendChild(option);
    }
    cloudRcloneStatus.textContent = `rclone: ${(result.remotes || []).length} remote(s) found`;
    appendCloudLog(`[rclone] Remotes: ${(result.remotes || []).join(", ") || "none"}`);
  } catch (err) {
    cloudRcloneStatus.textContent = `rclone: ${err}`;
    appendCloudLog(`[error] ${err}`);
    showToast(`rclone list failed: ${err}`);
  } finally {
    cloudBusy = false;
    syncCloudProviderFields();
  }
}

async function handleCloudRcloneTest() {
  if (!invoke || cloudBusy) return;
  const remote = cloudBackupRoot.value.trim();
  if (!remote) {
    showToast("Enter a remote destination first (for example gdrive:SteaMidraBackups)");
    return;
  }
  cloudBusy = true;
  syncCloudProviderFields();
  try {
    const result = await invoke("cloud_rclone_test_remote", {
      remote,
      rcloneExe: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
    });
    if (result.ok) {
      cloudRcloneStatus.textContent = "rclone: remote reachable";
      appendCloudLog(`[rclone] Remote reachable: ${remote}`);
      showToast("rclone remote reachable");
    } else {
      cloudRcloneStatus.textContent = `rclone: ${result.error || "remote test failed"}`;
      appendCloudLog(`[rclone] ${result.error || "remote test failed"}`);
      showToast(`rclone test failed: ${result.error || "unknown error"}`);
    }
  } catch (err) {
    cloudRcloneStatus.textContent = `rclone: ${err}`;
    appendCloudLog(`[error] ${err}`);
    showToast(`rclone test failed: ${err}`);
  } finally {
    cloudBusy = false;
    syncCloudProviderFields();
  }
}

async function handleCloudRcloneConfig() {
  if (!invoke || cloudBusy) return;
  try {
    const result = await invoke("cloud_rclone_open_config", {
      rcloneExe: cloudRcloneExe ? cloudRcloneExe.value.trim() : "",
    });
    appendCloudLog(`[rclone] ${result.message}`);
    showToast(result.message);
  } catch (err) {
    appendCloudLog(`[error] ${err}`);
    showToast(`Could not open rclone config: ${err}`);
  }
}

async function initCloudView() {
  await loadCloudProviderSettings();
  await loadCloudStatus();
  syncCloudProviderFields();
  if (!cloudInitialized) {
    cloudInitialized = true;
    await loadCloudAccounts();
    if (cloudSteam32.value.trim() || cloudAccount.value) await scanCloudLocations();
  }
}

async function initCloudEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("cloud-log", (event) => {
    appendCloudLog(event.payload);
  });
  await window.__TAURI__.event.listen("cloud-backup-progress", (event) => {
    renderCloudBackupProgress(event.payload);
  });
}

function appendToolsLog(line) {
  const text = String(line ?? "");
  const prefix = toolsLog.textContent && !toolsLog.textContent.endsWith("\n") ? "\n" : "";
  toolsLog.textContent += prefix + text + "\n";
  toolsLog.scrollTop = toolsLog.scrollHeight;
  recordGlobalLog(text, "tools");
}

function populateToolsGames() {
  const previous = toolsGameSelect.value;
  toolsGameSelect.replaceChildren();
  const manual = document.createElement("option");
  manual.value = "";
  manual.textContent = "Manual entry";
  toolsGameSelect.appendChild(manual);
  for (const game of games) {
    const option = document.createElement("option");
    option.value = String(game.app_id);
    option.textContent = `${game.name || `App ${game.app_id}`} (${game.app_id})`;
    option.dataset.name = game.name || "";
    option.dataset.path = game.path || "";
    toolsGameSelect.appendChild(option);
  }
  if (previous && [...toolsGameSelect.options].some((option) => option.value === previous)) {
    toolsGameSelect.value = previous;
  }
}

function toolsDlcRequest() {
  return {
    app_id: toolsAppId.value.trim(),
    game_dir: toolsGameDir.value.trim(),
    dlc_ids: toolsDlcIds.value.trim(),
    unlocker: toolsUnlocker.value,
  };
}

function renderToolsDlcStatus(status) {
  const data = status || {};
  toolsDlcStatusEl.replaceChildren();
  const addRow = (label, value, installed) => {
    const row = document.createElement("div");
    row.className = "dlc-row";
    const name = document.createElement("span");
    name.className = "dlc-name";
    name.textContent = label;
    row.appendChild(name);
    const kind = document.createElement("span");
    kind.className = installed ? "dlc-local" : "dlc-kind";
    kind.textContent = value;
    row.appendChild(kind);
    toolsDlcStatusEl.appendChild(row);
  };
  addRow("Detected platform", data.platform || "unknown");
  const compatible = Array.isArray(data.compatible) ? data.compatible.join(", ") : "";
  addRow("Compatible unlockers", compatible || "none");
  addRow(
    "CreamAPI",
    data.creamapi_installed ? "installed" : "not installed",
    Boolean(data.creamapi_installed)
  );
  addRow(
    "SmokeAPI",
    data.smokeapi_installed ? "installed" : "not installed",
    Boolean(data.smokeapi_installed)
  );
  addRow(
    "Uplay R1",
    data.uplay_r1_installed ? "installed" : "not installed",
    Boolean(data.uplay_r1_installed)
  );
  addRow(
    "Uplay R2",
    data.uplay_r2_installed ? "installed" : "not installed",
    Boolean(data.uplay_r2_installed)
  );
  addRow("Active unlocker", data.active_unlocker || "none");
}

async function refreshToolsDlcStatus() {
  if (!invoke) return;
  const appId = toolsAppId.value.trim();
  const gameDir = toolsGameDir.value.trim();
  if (!appId || !gameDir) {
    toolsDlcStatusEl.textContent = "Select a game or enter App ID and game folder first.";
    return;
  }
  try {
    const status = await invoke("tools_dlc_status", { appId, gameDir });
    renderToolsDlcStatus(status);
  } catch (err) {
    toolsDlcStatusEl.textContent = `Status failed: ${err}`;
  }
}

async function handleToolsDlcInstall() {
  if (!invoke || toolsBusy) return;
  const request = toolsDlcRequest();
  toolsBusy = true;
  toolsDlcInstall.disabled = true;
  appendToolsLog(`[desktop] Installing ${request.unlocker} for app ${request.app_id || "?"}...`);
  try {
    const status = await invoke("tools_dlc_install", { request });
    renderToolsDlcStatus(status);
    appendToolsLog(`[desktop] Installed ${request.unlocker} for app ${request.app_id}`);
    showToast(`${request.unlocker} installed`);
  } catch (err) {
    appendToolsLog(`[error] ${err}`);
    showToast(`Install failed: ${err}`);
  } finally {
    toolsBusy = false;
    toolsDlcInstall.disabled = false;
  }
}

async function handleToolsDlcUninstall() {
  if (!invoke || toolsBusy) return;
  const request = toolsDlcRequest();
  toolsBusy = true;
  toolsDlcUninstall.disabled = true;
  appendToolsLog(`[desktop] Uninstalling ${request.unlocker} for app ${request.app_id || "?"}...`);
  try {
    const status = await invoke("tools_dlc_uninstall", { request });
    renderToolsDlcStatus(status);
    appendToolsLog(`[desktop] Uninstalled ${request.unlocker} for app ${request.app_id}`);
    showToast(`${request.unlocker} uninstalled`);
  } catch (err) {
    appendToolsLog(`[error] ${err}`);
    showToast(`Uninstall failed: ${err}`);
  } finally {
    toolsBusy = false;
    toolsDlcUninstall.disabled = false;
  }
}

function renderToolsLinuxStatus(status) {
  const data = status || {};
  const sls = data.slssteam_installed
    ? `installed${data.slssteam_version ? ` (${data.slssteam_version})` : ""}`
    : "not installed";
  toolsLinuxStatusEl.textContent = `Linux: ${data.is_linux ? "yes" : "no"} · Steam: ${data.steam_type || "unknown"} · SLSsteam: ${sls} · Steam running: ${data.steam_running ? "yes" : "no"} · Updates: ${data.updates_state || "unknown"}`;
  toolsLinuxSetup.disabled = toolsBusy || !data.is_linux;
  toolsLinuxFixHash.disabled = toolsBusy || !data.is_linux;
  toolsLinuxBlockUpdates.disabled = toolsBusy;
  toolsLinuxUnblockUpdates.disabled = toolsBusy;
  toolsLinuxPermissions.disabled = toolsBusy;
  toolsLinuxFlatRepair.disabled = toolsBusy;
}

async function loadToolsLinuxStatus() {
  if (!invoke) return;
  try {
    const status = await invoke("tools_linux_status");
    renderToolsLinuxStatus(status);
  } catch (err) {
    toolsLinuxStatusEl.textContent = `Status failed: ${err}`;
  }
}

async function runToolsAction(label, command, args = {}) {
  if (!invoke || toolsBusy) return;
  toolsBusy = true;
  appendToolsLog(`[desktop] ${label}...`);
  try {
    const result = await invoke(command, args);
    if (result !== null && result !== undefined) {
      appendToolsLog(`[desktop] ${label} finished${typeof result === "string" ? `: ${result}` : ""}`);
    } else {
      appendToolsLog(`[desktop] ${label} finished`);
    }
    showToast(`${label} finished`);
  } catch (err) {
    appendToolsLog(`[error] ${err}`);
    showToast(`${label} failed: ${err}`);
  } finally {
    toolsBusy = false;
    await loadToolsLinuxStatus();
  }
}

async function handleToolsSafeMode() {
  if (!invoke || toolsBusy) return;
  toolsBusy = true;
  try {
    const result = await invoke("tools_linux_enable_safe_mode");
    appendToolsLog(`[desktop] ${result.message}`);
    showToast(result.message);
  } catch (err) {
    appendToolsLog(`[error] ${err}`);
    showToast(`SafeMode toggle failed: ${err}`);
  } finally {
    toolsBusy = false;
  }
}

async function handleToolsLinuxPermissions() {
  const gameDir = toolsGameDir.value.trim();
  if (!gameDir) {
    showToast("Enter a game folder first");
    return;
  }
  if (!invoke || toolsBusy) return;
  toolsBusy = true;
  appendToolsLog("[desktop] Fixing executable permissions...");
  try {
    const changed = await invoke("tools_linux_fix_permissions", { gameDir });
    appendToolsLog(`[desktop] Changed ${changed} file(s)`);
    showToast(`Updated ${changed} file(s)`);
  } catch (err) {
    appendToolsLog(`[error] ${err}`);
    showToast(`Permission fix failed: ${err}`);
  } finally {
    toolsBusy = false;
    await loadToolsLinuxStatus();
  }
}

async function handleToolsLinuxSetUpdates(blocked) {
  if (!invoke || toolsBusy) return;
  toolsBusy = true;
  try {
    const state = await invoke("tools_linux_set_updates", { blocked });
    appendToolsLog(`[desktop] Steam updates: ${state}`);
    showToast(`Steam updates ${state}`);
  } catch (err) {
    appendToolsLog(`[error] ${err}`);
    showToast(`Update toggle failed: ${err}`);
  } finally {
    toolsBusy = false;
    await loadToolsLinuxStatus();
  }
}

async function initToolsView() {
  populateToolsGames();
  if (appPlatform === "windows" && !steamDowngradeLoaded) {
    loadSteamDowngradeStatus(false);
  }
  await Promise.allSettled([
    loadToolsLinuxStatus(),
    loadToolsUtilityStatus(),
    toolsAppId.value.trim() && toolsGameDir.value.trim()
      ? refreshToolsDlcStatus()
      : Promise.resolve(),
  ]);
}

async function initToolsEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("tools-log", (event) => {
    appendToolsLog(event.payload);
  });
  await window.__TAURI__.event.listen("utility-log", (event) => {
    appendUtilityLog(event.payload);
  });
}

function appendUtilityLog(line) {
  const text = String(line ?? "");
  const prefix = utilityLog.textContent && !utilityLog.textContent.endsWith("\n") ? "\n" : "";
  utilityLog.textContent += prefix + text + "\n";
  utilityLog.scrollTop = utilityLog.scrollHeight;
  recordGlobalLog(text, "tools");
}

function renderAppListIds(ids) {
  if (!toolsApplistList) return;
  toolsApplistList.replaceChildren();
  const list = Array.isArray(ids) ? ids : [];
  if (!list.length) {
    const empty = document.createElement("span");
    empty.className = "muted-inline";
    empty.textContent = "No AppList ids.";
    toolsApplistList.appendChild(empty);
    return;
  }
  for (const id of list) {
    const chip = document.createElement("span");
    chip.className = "applist-chip";
    const label = document.createElement("span");
    label.textContent = String(id);
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "×";
    remove.title = `Remove ${id} from AppList`;
    remove.setAttribute("aria-label", `Remove App ${id} from AppList`);
    remove.addEventListener("click", () => handleToolsApplistRemove(String(id)));
    chip.append(label, remove);
    toolsApplistList.appendChild(chip);
  }
}

async function loadToolsUtilityStatus() {
  if (!invoke) return;
  try {
    const ids = await invoke("applist_ids");
    toolsApplistStatus.textContent = `AppList: ${ids.length} id(s)`;
    renderAppListIds(ids);
    const updates = await invoke("steam_updates_status");
    toolsUpdatesStatus.textContent = updates;
    const preview = await invoke("provider_preview");
    toolsProviderStatus.textContent = `Provider keys — valid: ${preview.valid}, invalid: ${preview.invalid}, duplicates: ${preview.duplicates}, already submitted: ${preview.already_submitted}`;
  } catch (err) {
    toolsProviderStatus.textContent = `Utility status failed: ${err}`;
  }
}

async function handleSidebarRestartSteam() {
  if (!invoke || sidebarRestartSteam.disabled) return;
  sidebarRestartSteam.disabled = true;
  try {
    const result = await invoke("restart_steam");
    const message = result?.message || "Steam restarted";
    showToast(message);
    recordGlobalLog(`[steam] ${message}`, "shell");
  } catch (err) {
    showToast(`Restart Steam failed: ${err}`);
    recordGlobalLog(`[error] Restart Steam failed: ${err}`, "shell");
  } finally {
    sidebarRestartSteam.disabled = false;
  }
}

async function runUtilityAction(label, command, args = {}) {
  if (!invoke || utilityBusy) return null;
  utilityBusy = true;
  appendUtilityLog(`[desktop] ${label}...`);
  try {
    const result = await invoke(command, args);
    if (result && typeof result === "object" && "message" in result) {
      appendUtilityLog(`[desktop] ${result.message}`);
      showToast(result.message || `${label} finished`);
    } else if (result !== null && result !== undefined) {
      appendUtilityLog(`[desktop] ${label} finished: ${result}`);
      showToast(`${label} finished`);
    } else {
      appendUtilityLog(`[desktop] ${label} finished`);
    }
    return result;
  } catch (err) {
    appendUtilityLog(`[error] ${err}`);
    showToast(`${label} failed: ${err}`);
    return null;
  } finally {
    utilityBusy = false;
    await loadToolsUtilityStatus();
    await loadProviderCacheStatus();
  }
}

async function handleToolsApplistAdd() {
  const raw = toolsApplistInput.value.trim();
  if (!raw) {
    showToast("Enter app IDs first");
    return;
  }
  const result = await runUtilityAction("Add AppList IDs", "applist_add", { raw });
  if (result) {
    toolsApplistInput.value = "";
    toolsApplistStatus.textContent = `AppList: ${result.ids.length} id(s), ${result.added} added`;
    renderAppListIds(result.ids);
  }
}

async function handleToolsApplistRemove(rawInput) {
  const raw = String(rawInput ?? toolsApplistInput.value).trim();
  if (!raw) {
    showToast("Enter AppList IDs or remove one from the list");
    return;
  }
  if (!window.confirm(`Remove ${raw} from the LumaCore AppList folder?`)) return;
  const result = await runUtilityAction("Remove AppList IDs", "applist_remove", { raw });
  if (result) {
    toolsApplistInput.value = "";
    toolsApplistStatus.textContent = `AppList: ${result.ids.length} id(s), ${result.removed} removed`;
    renderAppListIds(result.ids);
  }
}

async function handleToolsLetUpdates(enable) {
  if (!invoke || utilityBusy) return;
  const raw = toolsLetupdatesAppid.value.trim();
  if (!/^\d+$/.test(raw)) {
    showToast("Enter a numeric App ID");
    return;
  }
  utilityBusy = true;
  try {
    if (enable === null) {
      const enabled = await invoke("let_updates_status", { appId: Number(raw) });
      toolsLetupdatesStatus.textContent = enabled ? "Override enabled" : "Override disabled";
      appendUtilityLog(`[let-updates] App ${raw}: ${enabled ? "enabled" : "disabled"}`);
    } else {
      const result = await invoke("let_updates_set", {
        appId: Number(raw),
        enabled: enable,
      });
      toolsLetupdatesStatus.textContent = enable ? "Override enabled" : "Override disabled";
      appendUtilityLog(`[let-updates] ${result.message}`);
      showToast(result.message);
    }
  } catch (err) {
    appendUtilityLog(`[error] ${err}`);
    showToast(`LetUpdate action failed: ${err}`);
  } finally {
    utilityBusy = false;
  }
}

function closeUpdateManifestsModal() {
  if (umModal) umModal.hidden = true;
}

async function openUpdateManifestsModal() {
  if (!invoke || utilityBusy) return;
  if (umModal) umModal.hidden = false;
  if (umRun) umRun.disabled = true;
  if (umCount) umCount.textContent = "Loading...";
  if (umGameList) {
    umGameList.replaceChildren();
    const loading = document.createElement("span");
    loading.className = "empty-inline";
    loading.textContent = "Loading games...";
    umGameList.appendChild(loading);
  }
  if (umToggleAll) umToggleAll.textContent = "Deselect All";
  try {
    const [games, excludesRaw] = await Promise.all([
      invoke("update_manifests_games"),
      invoke("get_setting", { key: "manifest_update_excludes" }),
    ]);
    const excluded = new Set(
      String(excludesRaw || "")
        .split(",")
        .map((item) => item.trim())
        .filter(Boolean)
    );
    umGameList.replaceChildren();
    if (!games.length) {
      const empty = document.createElement("span");
      empty.className = "empty-inline";
      empty.textContent = "No saved Lua files found.";
      umGameList.appendChild(empty);
      if (umCount) umCount.textContent = "0 games";
      if (umRun) umRun.disabled = true;
      return;
    }
    for (const game of games) {
      const row = document.createElement("label");
      row.className = "lu-row";
      const box = document.createElement("input");
      box.type = "checkbox";
      box.dataset.appid = String(game.app_id);
      box.checked = !excluded.has(String(game.app_id));
      const name = document.createElement("span");
      name.className = "lu-name";
      name.textContent = game.name || `App ${game.app_id}`;
      const id = document.createElement("span");
      id.className = "lu-id";
      id.textContent = `App ${game.app_id}`;
      row.append(box, name, id);
      umGameList.appendChild(row);
    }
    if (umCount) umCount.textContent = `${games.length} game${games.length === 1 ? "" : "s"}`;
    if (umRun) umRun.disabled = false;
  } catch (err) {
    umGameList.replaceChildren();
    const error = document.createElement("span");
    error.className = "empty-inline";
    error.textContent = `Could not load AppList games: ${err}`;
    umGameList.appendChild(error);
    if (umCount) umCount.textContent = "Load failed";
    showToast(`Manifest update list failed: ${err}`);
  }
}

async function executeManifestUpdate() {
  if (!invoke || utilityBusy) return;
  utilityBusy = true;
  toolsUpdateManifests.disabled = true;
  appendUtilityLog("[manifest] Updating installed AppList manifests...");
  try {
    const report = await invoke("update_manifests");
    const line = `[manifest] Done: ${report.updated} updated, ${report.skipped} skipped, ${report.failed.length} failed`;
    appendUtilityLog(line);
    showToast(line);
    await loadToolsUtilityStatus();
  } catch (err) {
    appendUtilityLog(`[error] ${err}`);
    showToast(`Manifest update failed: ${err}`);
  } finally {
    utilityBusy = false;
    toolsUpdateManifests.disabled = false;
  }
}

async function handleUmRun() {
  if (!invoke || utilityBusy) return;
  const unchecked = [...umGameList.querySelectorAll('input[type="checkbox"]:not(:checked)')]
    .map((box) => box.dataset.appid)
    .filter(Boolean);
  umRun.disabled = true;
  try {
    await invoke("set_setting", {
      key: "manifest_update_excludes",
      value: unchecked.join(","),
    });
    const field = settingsFields.find((item) => item.key === "manifest_update_excludes");
    if (field) field.value = unchecked.join(",");
    closeUpdateManifestsModal();
    await executeManifestUpdate();
  } catch (err) {
    showToast(`Could not save manifest excludes: ${err}`);
    umRun.disabled = false;
  }
}

async function handleToolsUpdateManifests() {
  await openUpdateManifestsModal();
}

async function handleToolsVdfExtract() {
  if (!invoke || utilityBusy) return;
  utilityBusy = true;
  const path = toolsVdfPath.value.trim();
  try {
    const keys = await invoke("vdf_depot_keys", { path: path || null });
    toolsVdfOut.textContent = keys.length
      ? keys.map((item) => `${item.depot_id}: ${item.decryption_key}`).join("\n")
      : "No depot keys found in config.vdf.";
    showToast(`Extracted ${keys.length} depot key(s)`);
  } catch (err) {
    toolsVdfOut.textContent = `Extract failed: ${err}`;
    showToast(`Depot key extraction failed: ${err}`);
  } finally {
    utilityBusy = false;
  }
}

async function handleToolsSteamUpdates(blocked) {
  if (!invoke || utilityBusy) return;
  utilityBusy = true;
  try {
    const state = await invoke("steam_updates_set", { blocked });
    toolsUpdatesStatus.textContent = state;
    appendUtilityLog(`[steam] Steam updates: ${state}`);
    showToast(`Steam updates: ${state}`);
  } catch (err) {
    appendUtilityLog(`[error] ${err}`);
    showToast(`Steam updates toggle failed: ${err}`);
  } finally {
    utilityBusy = false;
  }
}

async function openExternalUrl(url) {
  if (!invoke) return;
  try {
    await invoke("open_external_url", { url });
  } catch (err) {
    showToast(`Could not open link: ${err}`);
  }
}

async function initLinuxGuideEvents() {
  const setup = document.getElementById("guide-linux-setup");
  if (setup) {
    setup.addEventListener("click", () => runToolsAction("Linux setup", "tools_linux_setup"));
  }
  const fixHash = document.getElementById("guide-fix-hash");
  if (fixHash) {
    fixHash.addEventListener("click", () => runToolsAction("SLSsteam hash fix", "tools_linux_fix_hash"));
  }
  const gaming = document.getElementById("guide-gaming-mode");
  if (gaming) {
    gaming.addEventListener("click", () => runToolsAction("Gaming Mode patch", "tools_linux_patch_gaming_mode"));
  }
  const safeMode = document.getElementById("guide-safe-mode");
  if (safeMode) safeMode.addEventListener("click", handleToolsSafeMode);
  document.querySelectorAll("[data-external-url]").forEach((button) => {
    button.addEventListener("click", () => openExternalUrl(button.dataset.externalUrl || ""));
  });
}

function renderUpdateStatus(status, quiet) {
  appUpdateStatus = status;
  updateStatus.textContent = status.message || "";
  updateResult.replaceChildren();
  updateResult.hidden = !status.ok;
  if (status.ok) {
    const rows = [
      ["Current version", `v${status.current_version}`],
      ["Latest release", status.latest_version || "(unknown)"],
      ["Release name", status.release_name || ""],
    ];
    for (const [label, value] of rows) {
      if (!value) continue;
      const row = document.createElement("div");
      row.className = "dlc-row";
      const name = document.createElement("span");
      name.className = "dlc-name";
      name.textContent = label;
      row.appendChild(name);
      const text = document.createElement("span");
      text.className = "dlc-id";
      text.textContent = value;
      row.appendChild(text);
      updateResult.appendChild(row);
    }
    if (status.release_url) {
      const open = makeButton("Open release page", "primary", async () => {
        try {
          await invoke("open_release_page", { url: status.release_url });
        } catch (err) {
          showToast(`Could not open release page: ${err}`);
        }
      });
      updateResult.appendChild(open);
    }
  }
  updateBadge.hidden = !(status.ok && status.update_available);
  updateBadge.textContent = status.ok && status.update_available
    ? `Update ${status.latest_version} available`
    : "Update available";
  if (!quiet && status.message) showToast(status.message);
}

async function checkAppUpdate(quiet = false) {
  if (!invoke || shellBusy) return;
  shellBusy = true;
  updateCheck.disabled = true;
  if (!quiet) updateStatus.textContent = "Checking...";
  try {
    const status = await invoke("app_update_check");
    renderUpdateStatus(status, quiet);
  } catch (err) {
    const message = `Could not check for updates: ${err}`;
    updateStatus.textContent = message;
    if (!quiet) showToast(message);
  } finally {
    shellBusy = false;
    updateCheck.disabled = false;
  }
}

function renderUriStatus(status) {
  uriStatus = status;
  if (!status.supported) {
    uriStatusEl.textContent = "midra:// registration is Windows-only.";
  } else {
    uriStatusEl.textContent = status.registered
      ? `Registered: ${status.key_path}`
      : `Not registered (${status.key_path})`;
  }
  uriRegister.disabled = !status.supported || Boolean(status.registered);
  uriUnregister.disabled = !status.supported || !status.registered;
}

async function loadShellStatus() {
  if (!invoke) return;
  if (appUpdateStatus) renderUpdateStatus(appUpdateStatus, true);
  try {
    renderUriStatus(await invoke("uri_protocol_status"));
  } catch (err) {
    uriStatusEl.textContent = `Protocol status failed: ${err}`;
  }
}

async function handleUriRegistration(register) {
  if (!invoke || shellBusy) return;
  shellBusy = true;
  uriRegister.disabled = true;
  uriUnregister.disabled = true;
  try {
    const status = register
      ? await invoke("register_uri_protocol")
      : await invoke("unregister_uri_protocol");
    renderUriStatus(status);
    showToast(register ? "midra:// protocol registered" : "midra:// protocol unregistered");
  } catch (err) {
    showToast(`Protocol ${register ? "registration" : "removal"} failed: ${err}`);
    await loadShellStatus();
  } finally {
    shellBusy = false;
  }
}

function handleLaunchRequest(request) {
  if (!request || !request.kind || request.kind === "show") return;
  if (request.kind === "file" && request.path) {
    switchView("add");
    addSource.value = "local";
    updateSourceFields();
    addLocalPath.value = request.path;
    appendAddLog(`[desktop] Opened file from launch: ${request.path}`);
    showToast(`Loaded ${request.path} into Add Game`);
    return;
  }
  if (request.kind === "uri" && request.app_id) {
    switchView("add");
    addSource.value = "freelua";
    updateSourceFields();
    addAppId.value = String(request.app_id);
    addDownloadContent.checked = request.action !== "download";
    addQueue.checked = false;
    addDownloadContent.disabled = false;
    appendAddLog(
      `[desktop] midra://${request.action} for ${request.app_id} loaded into Add Game`
    );
    showToast(`midra://${request.action} ${request.app_id} loaded into Add Game`);
  }
}

async function takePendingLaunchRequest() {
  if (!invoke) return;
  try {
    const request = await invoke("take_launch_request");
    if (request) handleLaunchRequest(request);
  } catch (err) {
    console.debug("launch request failed", err);
  }
}

async function maybeAutoCheckUpdate() {
  if (!invoke) return;
  try {
    const value = await invoke("get_setting", { key: "auto_update_check" });
    if (String(value).toLowerCase() === "true") {
      await checkAppUpdate(true);
    }
  } catch (err) {
    console.debug("auto update check unavailable", err);
  }
}

async function initShellEvents() {
  updateCheck.addEventListener("click", () => checkAppUpdate(false));
  updateBadge.addEventListener("click", () => {
    switchView("settings");
    checkAppUpdate(false);
  });
  uriRegister.addEventListener("click", () => handleUriRegistration(true));
  uriUnregister.addEventListener("click", () => handleUriRegistration(false));
  if (window.__TAURI__ && window.__TAURI__.event) {
    await window.__TAURI__.event.listen("launch-request", (event) => {
      handleLaunchRequest(event.payload);
    });
    await window.__TAURI__.event.listen("ryuu-login", (event) => {
      const payload = event.payload || {};
      const message = payload.message || "Ryuu login finished.";
      if (providerKeysStatus) providerKeysStatus.textContent = message;
      showToast(message);
      refreshRyuuSessionStatus();
    });
  }
}

async function openFolder(game) {
  try {
    await invoke("open_folder", { path: game.path });
  } catch (err) {
    showToast(`Could not open folder: ${err}`);
  }
}

async function removeGame(game, mode) {
  const prompt =
    mode === "full"
      ? `Delete ${game.name} from disk and remove its SteaMidra metadata?`
      : `Remove ${game.name} from SteaMidra's library metadata?`;
  if (!window.confirm(prompt)) return;
  try {
    const result = await invoke("remove_game", {
      appId: String(game.app_id),
      gamePath: game.path || "",
      mode,
    });
    showToast(result.message || "Done");
    await loadLibrary();
  } catch (err) {
    showToast(`Remove failed: ${err}`);
  }
}

function scheduleIdleTask(task, delay = 900) {
  setTimeout(() => {
    try {
      const result = task();
      if (result && typeof result.catch === "function") {
        result.catch((err) => console.debug("idle task failed", err));
      }
    } catch (err) {
      console.debug("idle task failed", err);
    }
  }, delay);
}

async function init() {
  initNativePickers();
  window.addEventListener("error", (event) => {
    recordGlobalLog(`[error] ${event.message || event.error || "unknown error"}`, "ui");
  });
  window.addEventListener("unhandledrejection", (event) => {
    recordGlobalLog(`[error] ${event.reason || "unhandled rejection"}`, "ui");
  });
  searchEl.addEventListener("input", render);
  libraryManagedOnly.addEventListener("change", render);
  refreshBtn.addEventListener("click", loadLibrary);
  tabHome.addEventListener("click", () => switchView("home"));
  tabLogs.addEventListener("click", () => switchView("logs"));
  tabLibrary.addEventListener("click", () => switchView("library"));
  tabStore.addEventListener("click", () => switchView("store"));
  tabAdd.addEventListener("click", () => switchView("add"));
  tabOlder.addEventListener("click", () => switchView("older"));
  tabFix.addEventListener("click", () => switchView("fix"));
  tabDownloads.addEventListener("click", () => switchView("queue"));
  tabCloud.addEventListener("click", () => switchView("cloud"));
  tabTools.addEventListener("click", () => switchView("tools"));
  tabSettings.addEventListener("click", () => switchView("settings"));
  addSource.addEventListener("change", updateSourceFields);
  addQueue.addEventListener("change", () => {
    addDownloadContent.disabled = addQueue.checked;
  });
  addForm.addEventListener("submit", handleAddSubmit);
  addCancel.addEventListener("click", handleAddCancel);
  addClearLog.addEventListener("click", () => {
    addLog.textContent = "";
  });
  addRecentRefresh.addEventListener("click", refreshRecentFiles);
  addRecentClear.addEventListener("click", async () => {
    try {
      await invoke("recent_files_clear");
      await refreshRecentFiles();
      showToast("Recent files cleared");
    } catch (err) {
      showToast(`Could not clear recent files: ${err}`);
    }
  });
  addRecentSelect.addEventListener("change", () => {
    if (!addRecentSelect.value) return;
    addSource.value = "local";
    updateSourceFields();
    addLocalPath.value = addRecentSelect.value;
  });
  batchScan.addEventListener("click", handleBatchScan);
  batchImport.addEventListener("click", handleBatchImport);
  fixGameSelect.addEventListener("change", () => {
    const option = fixGameSelect.selectedOptions[0];
    if (!option || !option.value) return;
    fixAppId.value = option.value;
    fixGameName.value = option.dataset.name || "";
    fixGameDir.value = option.dataset.path || "";
  });
  fixEmuRadios.forEach((radio) => radio.addEventListener("change", updateFixEmuFields));
  fixGseAuth.addEventListener("change", updateFixGseFields);
  fixSubmit.addEventListener("click", handleFixSubmit);
  fixRestore.addEventListener("click", handleRestore);
  fixCheckDrm.addEventListener("click", handleCheckDrm);
  fixCheckDlc.addEventListener("click", handleCheckDlc);
  fixMultiplayer.addEventListener("click", handleMultiplayerFix);
  fixCrackSubmit.addEventListener("click", handleCrackFix);
  fixSteamstub.addEventListener("click", handleSteamStubUnpack);
  fixSteamauto.addEventListener("click", handleSteamAuto);
  fixClearLog.addEventListener("click", () => {
    fixLog.textContent = "";
  });
  queueStart.addEventListener("click", handleQueueStart);
  queuePauseAll.addEventListener("click", () => queueAction("queue_pause_all"));
  queueResumeAll.addEventListener("click", () => queueAction("queue_resume_all"));
  queueClearFinished.addEventListener("click", () => queueAction("queue_clear_finished"));
  queueClearHistory.addEventListener("click", handleQueueClearHistory);
  queueRequeue.addEventListener("click", () => queueAction("queue_requeue_interrupted"));
  queueEnqueue.addEventListener("click", handleQueueEnqueue);
  storeSearch.addEventListener("click", handleStoreSearch);
  storeQuery.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      handleStoreSearch();
    }
  });
  storeSort.value = storeState.sortBy;
  storeSort.addEventListener("change", () => {
    storeState.sortBy = storeSort.value;
    storeState.page = 0;
    loadStore();
  });
  storeBlockNsfw.addEventListener("change", handleStoreBlockNsfw);
  storeSelectMode.addEventListener("click", handleStoreSelectMode);
  storeViewGrid.addEventListener("click", () => handleStoreViewMode("grid"));
  storeViewList.addEventListener("click", () => handleStoreViewMode("list"));
  storeToggleImages.addEventListener("click", handleStoreToggleImages);
  storeSelectAllPage.addEventListener("click", handleStoreSelectAllPage);
  storeSelectClear.addEventListener("click", handleStoreSelectClear);
  storeSelectDownload.addEventListener("click", handleStoreQueueSelected);
  storeDownloadSource.addEventListener("change", syncStoreDownloadSourceFields);
  if (storeDownloadRefreshBranches) {
    storeDownloadRefreshBranches.addEventListener("click", handleStoreRefreshBranches);
  }
  if (storeDownloadRequestBranch) {
    storeDownloadRequestBranch.addEventListener("click", handleStoreRequestBranch);
  }
  if (storeDownloadCrackOlder) {
    storeDownloadCrackOlder.addEventListener("click", handleStoreCrackOlder);
  }
  if (storeDownloadCrackSource) {
    storeDownloadCrackSource.addEventListener("click", handleStoreCrackSource);
  }
  storeDownloadTargetOs.addEventListener("change", updateStoreDownloadSummary);
  storeDownloadPickDepots.addEventListener("click", () => {
    if (storeDownloadGame) {
      openStoreDepotPicker(storeDownloadGame.app_id, storeDownloadGame.name);
    }
  });
  storeDownloadLibrary.addEventListener("click", () => startStoreDownload("library"));
  storeDownloadNative.addEventListener("click", () => startStoreDownload("native"));
  storeDownloadStop.addEventListener("click", handleStoreDownloadStop);
  storeDownloadClose.addEventListener("click", closeStoreDownloadModal);
  storeDownloadModal.addEventListener("click", (event) => {
    if (event.target === storeDownloadModal) closeStoreDownloadModal();
  });
  depotPickerOk.addEventListener("click", handleDepotPickerOk);
  depotPickerCancel.addEventListener("click", closeDepotPicker);
  depotPickerSteamdb.addEventListener("click", () => {
    if (invoke && storeDepotAppId) {
      invoke("open_steam_url", {
        url: `https://steamdb.info/app/${storeDepotAppId}/depots/`,
      }).catch((err) => showToast(`Could not open SteamDB: ${err}`));
    }
  });
  depotPickerModal.addEventListener("click", (event) => {
    if (event.target === depotPickerModal) closeDepotPicker();
  });
  depotFilesDeselect.addEventListener("click", handleDepotFilesDeselect);
  depotFilesOk.addEventListener("click", handleDepotFilesOk);
  depotFilesCancel.addEventListener("click", closeDepotFiles);
  depotFilesModal.addEventListener("click", (event) => {
    if (event.target === depotFilesModal) closeDepotFiles();
  });
  storeRefreshMetadata.addEventListener("click", handleStoreRefreshMetadata);
  storeConnect.addEventListener("click", handleStoreConnect);
  storeDisconnect.addEventListener("click", handleStoreDisconnect);
  storePrev.addEventListener("click", () => handleStorePage(-1));
  storeNext.addEventListener("click", () => handleStorePage(1));
  storeCategories.querySelectorAll(".category-chip").forEach((chip) => {
    chip.addEventListener("click", () => handleStoreCategory(chip.dataset.tag || ""));
  });
  olderGameSelect.addEventListener("change", () => {
    const option = olderGameSelect.selectedOptions[0];
    if (!option || !option.value) return;
    olderAppId.value = option.value;
    olderGameName.value = option.dataset.name || "";
    olderLibraryPath.value = libraryPathFromGameDir(option.dataset.path || "");
  });
  olderSubmit.addEventListener("click", handleOlderSubmit);
  if (olderUnlock) olderUnlock.addEventListener("click", handleOlderUnlock);
  olderImportHtml.addEventListener("click", handleOlderImportHtml);
  olderOpenSteamdb.addEventListener("click", handleOlderOpenSteamdb);
  olderClearLog.addEventListener("click", () => {
    olderLog.textContent = "";
  });
  cloudScanLocations.addEventListener("click", scanCloudLocations);
  cloudScanBackups.addEventListener("click", scanCloudBackups);
  cloudBackupSelected.addEventListener("click", handleCloudBackup);
  if (cloudSaveId) cloudSaveId.addEventListener("click", handleCloudSaveSteam32);
  if (cloudAccount) {
    cloudAccount.addEventListener("change", () => {
      if (cloudAccount.value && cloudSteam32) cloudSteam32.value = cloudAccount.value;
    });
  }
  cloudProvider.addEventListener("change", () => {
    if (cloudBackupRoot && cloudProviderRoots[cloudActiveProvider] !== undefined) {
      cloudProviderRoots[cloudActiveProvider] = cloudBackupRoot.value.trim();
    }
    cloudActiveProvider = cloudProvider.value;
    if (cloudBackupRoot) cloudBackupRoot.value = cloudProviderRoots[cloudActiveProvider] || "";
    syncCloudProviderFields();
    if (invoke) {
      invoke("set_setting", { key: "cloud_provider", value: cloudProvider.value }).catch(
        (err) => console.debug("cloud provider save failed", err)
      );
    }
  });
  if (cloudProviderSave) cloudProviderSave.addEventListener("click", handleCloudSaveProvider);
  if (cloudRcloneChips) {
    cloudRcloneChips.querySelectorAll("button[data-prefix]").forEach((chip) => {
      chip.addEventListener("click", () => {
        if (cloudBackupRoot) cloudBackupRoot.value = chip.dataset.prefix || "";
        cloudRcloneChips.querySelectorAll("button").forEach((item) => {
          item.classList.toggle("active", item === chip);
        });
      });
    });
  }
  cloudRcloneList.addEventListener("click", handleCloudRcloneList);
  cloudRcloneTest.addEventListener("click", handleCloudRcloneTest);
  cloudRcloneConfig.addEventListener("click", handleCloudRcloneConfig);
  cloudDriveConnect.addEventListener("click", handleCloudDriveConnect);
  cloudDriveDisconnect.addEventListener("click", handleCloudDriveDisconnect);
  cloudCustomSave.addEventListener("click", () => handleCloudCustomPath(false));
  cloudCustomClear.addEventListener("click", () => handleCloudCustomPath(true));
  toolsGameSelect.addEventListener("change", () => {
    const option = toolsGameSelect.selectedOptions[0];
    if (!option || !option.value) return;
    toolsAppId.value = option.value;
    toolsGameDir.value = option.dataset.path || "";
    refreshToolsDlcStatus();
  });
  toolsDlcCheck.addEventListener("click", refreshToolsDlcStatus);
  toolsDlcInstall.addEventListener("click", handleToolsDlcInstall);
  toolsDlcUninstall.addEventListener("click", handleToolsDlcUninstall);
  toolsLinuxSetup.addEventListener("click", () => runToolsAction("Linux setup", "tools_linux_setup"));
  toolsLinuxFixHash.addEventListener("click", () => runToolsAction("SLSsteam hash fix", "tools_linux_fix_hash"));
  toolsLinuxBlockUpdates.addEventListener("click", () => handleToolsLinuxSetUpdates(true));
  toolsLinuxUnblockUpdates.addEventListener("click", () => handleToolsLinuxSetUpdates(false));
  toolsLinuxPermissions.addEventListener("click", handleToolsLinuxPermissions);
  toolsLinuxFlatRepair.addEventListener("click", () => runToolsAction("Flat-file repair", "tools_linux_repair_flat_files"));
  toolsLinuxGamingMode.addEventListener("click", () => runToolsAction("Gaming Mode patch", "tools_linux_patch_gaming_mode"));
  toolsLinuxSafeMode.addEventListener("click", handleToolsSafeMode);
  toolsClearLog.addEventListener("click", () => {
    toolsLog.textContent = "";
  });
  toolsApplistAdd.addEventListener("click", handleToolsApplistAdd);
  if (toolsApplistRemove) {
    toolsApplistRemove.addEventListener("click", () => handleToolsApplistRemove());
  }
  if (toolsOpenLinuxGuide) {
    toolsOpenLinuxGuide.addEventListener("click", () => switchView("linux-guide"));
  }
  toolsApplistRefresh.addEventListener("click", loadToolsUtilityStatus);
  toolsUpdatesBlock.addEventListener("click", () => handleToolsSteamUpdates(true));
  toolsUpdatesUnblock.addEventListener("click", () => handleToolsSteamUpdates(false));
  toolsLetupdatesCheck.addEventListener("click", () => handleToolsLetUpdates(null));
  toolsLetupdatesEnable.addEventListener("click", () => handleToolsLetUpdates(true));
  toolsLetupdatesDisable.addEventListener("click", () => handleToolsLetUpdates(false));
  toolsVdfExtract.addEventListener("click", handleToolsVdfExtract);
  toolsRestartSteam.addEventListener("click", () => runUtilityAction("Restart Steam", "restart_steam"));
  sidebarRestartSteam.addEventListener("click", handleSidebarRestartSteam);
  toolsContextInstall.addEventListener("click", () => runUtilityAction("Install context menu", "context_menu_install"));
  toolsContextUninstall.addEventListener("click", () => runUtilityAction("Uninstall context menu", "context_menu_uninstall"));
  toolsProviderUpdate.addEventListener("click", () => runUtilityAction("Update provider cache", "provider_update"));
  toolsProviderSubmit.addEventListener("click", () => runUtilityAction("Submit provider keys", "provider_submit"));
  toolsProviderReset.addEventListener("click", () => runUtilityAction("Reset submitted keys", "provider_reset"));
  toolsUpdateManifests.addEventListener("click", handleToolsUpdateManifests);
  if (umRun) umRun.addEventListener("click", handleUmRun);
  if (umCancel) umCancel.addEventListener("click", closeUpdateManifestsModal);
  if (umModal) {
    umModal.addEventListener("click", (event) => {
      if (event.target === umModal) closeUpdateManifestsModal();
    });
  }
  if (umToggleAll) {
    umToggleAll.addEventListener("click", () => {
      const boxes = [...umGameList.querySelectorAll('input[type="checkbox"]')];
      const allChecked = boxes.length > 0 && boxes.every((box) => box.checked);
      for (const box of boxes) box.checked = !allChecked;
      umToggleAll.textContent = allChecked ? "Select All" : "Deselect All";
    });
  }
  if (tabLinuxGuide) {
    tabLinuxGuide.addEventListener("click", () => switchView("linux-guide"));
  }
  initLinuxGuideEvents();
  toolsUtilityClearLog.addEventListener("click", () => {
    utilityLog.textContent = "";
  });
  homeGameSearch.addEventListener("input", renderHomeGames);
  homeRefreshGames.addEventListener("click", loadLibrary);
  if (homeSourceSteam) homeSourceSteam.addEventListener("change", () => setHomeSourceMode("steam"));
  if (homeSourceOutside) homeSourceOutside.addEventListener("change", () => setHomeSourceMode("outside"));
  if (homeOutsidePath) homeOutsidePath.addEventListener("input", () => syncHomeOutsideTarget(true));
  if (homeOutsideName) homeOutsideName.addEventListener("input", () => syncHomeOutsideTarget());
  if (homeOutsideAppId) homeOutsideAppId.addEventListener("input", () => syncHomeOutsideTarget());
  homeOpenLogs.addEventListener("click", () => switchView("logs"));
  homeLcSetup.addEventListener("click", handleLcSetup);
  homeLcOnline.addEventListener("click", handleLcOnlineFix);
  homeLcMultiplayer.addEventListener("click", handleLcMultiplayer);
  homeLcDeactivate.addEventListener("click", handleLcDeactivate);
  quickGoldberg.addEventListener("click", handleQuickGoldberg);
  quickSteamstub.addEventListener("click", handleQuickSteamStub);
  quickSteamauto.addEventListener("click", handleQuickSteamAuto);
  quickDlc.addEventListener("click", handleQuickDlcCheck);
  quickLetupdates.addEventListener("click", handleQuickLetUpdates);
  quickCrackfiles.addEventListener("click", handleQuickCrackFiles);
  steamautoQuickFull.addEventListener("click", () => closeSteamautoModal("full"));
  steamautoQuickSafe.addEventListener("click", () => closeSteamautoModal("steamless_only"));
  steamautoQuickCancel.addEventListener("click", () => closeSteamautoModal(null));
  steamautoQuickModal.addEventListener("click", (event) => {
    if (event.target === steamautoQuickModal) closeSteamautoModal(null);
  });
  crackFilesCancel.addEventListener("click", () => closeCrackCandidateModal(null));
  crackFilesModal.addEventListener("click", (event) => {
    if (event.target === crackFilesModal) closeCrackCandidateModal(null);
  });
  luSave.addEventListener("click", handleLetUpdatesSave);
  luCancel.addEventListener("click", closeLetUpdatesModal);
  luHelperAdd.addEventListener("click", () => handleLetUpdatesHelper(true));
  luHelperRemove.addEventListener("click", () => handleLetUpdatesHelper(false));
  luSearch.addEventListener("input", renderLetUpdatesGames);
  luToggleAll.addEventListener("click", () => {
    const boxes = [...luGameList.querySelectorAll('input[type="checkbox"]')];
    const allChecked = boxes.length > 0 && boxes.every((box) => box.checked);
    for (const box of boxes) {
      box.checked = !allChecked;
      box.dispatchEvent(new Event("change"));
    }
  });
  letUpdatesModal.addEventListener("click", (event) => {
    if (event.target === letUpdatesModal) closeLetUpdatesModal();
  });
  window.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (!steamautoQuickModal.hidden) closeSteamautoModal(null);
    if (!crackFilesModal.hidden) closeCrackCandidateModal(null);
    if (!letUpdatesModal.hidden) closeLetUpdatesModal();
    if (umModal && !umModal.hidden) closeUpdateManifestsModal();
    if (tutorialModal && !tutorialModal.hidden) finishTutorial();
  });
  lumacoreWarningDowngrade.addEventListener("click", () => {
    switchView("tools");
    requestAnimationFrame(() => {
      if (steamDowngradeCard) {
        steamDowngradeCard.scrollIntoView({ behavior: "smooth", block: "center" });
      }
      if (steamDowngradeSelect) steamDowngradeSelect.focus();
    });
  });
  steamDowngradeRefresh.addEventListener("click", () => loadSteamDowngradeStatus(true));
  steamDowngradeApply.addEventListener("click", handleSteamDowngradeApply);
  steamDowngradeRestore.addEventListener("click", handleSteamDowngradeRestore);
  steamDowngradeSelect.addEventListener("change", updateSteamDowngradeBusy);
  document.querySelectorAll(".setup-open").forEach((button) => {
    button.addEventListener("click", () => switchView("home"));
  });
  logFilters.querySelectorAll(".log-filter").forEach((button) => {
    button.addEventListener("click", () => {
      logFilter = button.dataset.logLevel || "all";
      logFilters.querySelectorAll(".log-filter").forEach((item) => {
        item.classList.toggle("active", item === button);
      });
      renderLogs();
    });
  });
  logCopy.addEventListener("click", copyLogs);
  logClear.addEventListener("click", () => {
    globalLogs = [];
    renderLogs();
    renderHomeLiveLog();
    showToast("Logs cleared");
  });
  settingsTabs.querySelectorAll(".settings-tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      currentSettingsTab = tab.dataset.settingsTab || "theme";
      renderSettings();
    });
  });
  themeFilters.querySelectorAll(".theme-filter").forEach((button) => {
    button.addEventListener("click", () => {
      themeFilter = button.dataset.themeFilter || "all";
      themeFilters.querySelectorAll(".theme-filter").forEach((item) => {
        item.classList.toggle("active", item === button);
      });
      renderThemeGrid();
    });
  });
  themeApply.addEventListener("click", handleThemeApply);
  themeClear.addEventListener("click", handleThemeClear);
  if (settingsAvatarApply) settingsAvatarApply.addEventListener("click", handleApplyGlobalAvatar);
  if (settingsAvatarPath) settingsAvatarPath.addEventListener("change", previewAvatarPathInput);
  const providerActions = [
    ["provider-hubcap-save", "provider-hubcap-key", "morrenus_key", "Hubcap API key"],
    ["provider-ryuu-save", "provider-ryuu-key", "ryuu_key", "Ryuu reseller key"],
    ["provider-ryuu-api-save", "provider-ryuu-api-key", "ryuu_api_key", "Ryuu premium API key"],
    ["provider-depotbox-save", "provider-depotbox-key", "depotbox_key", "DepotBox API key"],
    [
      "provider-steam-web-api-save",
      "provider-steam-web-api-key",
      "steam_web_api_key",
      "Steam Web API key",
    ],
    ["provider-manifesthub-save", "provider-manifesthub-key", "manifesthub_api_key", "ManifestHub API key"],
  ];
  for (const [buttonId, inputId, key, label] of providerActions) {
    const button = document.getElementById(buttonId);
    if (button) {
      button.addEventListener("click", () => saveProviderKey(inputId, key, label));
    }
  }
  const providerRyuuTest = document.getElementById("provider-ryuu-test");
  if (providerRyuuTest) providerRyuuTest.addEventListener("click", () => runProviderKeyTest(false));
  const providerRyuuApiTest = document.getElementById("provider-ryuu-api-test");
  if (providerRyuuApiTest) {
    providerRyuuApiTest.addEventListener("click", () => runProviderKeyTest(true));
  }
  if (providerRyuuDiscordLogin) {
    providerRyuuDiscordLogin.addEventListener("click", handleRyuuDiscordLogin);
  }
  if (providerRyuuDiscordLogout) {
    providerRyuuDiscordLogout.addEventListener("click", handleRyuuDiscordLogout);
  }
  if (settingsReplayTutorial) settingsReplayTutorial.addEventListener("click", startTutorial);
  if (tutorialSkip) tutorialSkip.addEventListener("click", finishTutorial);
  if (tutorialBack) tutorialBack.addEventListener("click", handleTutorialBack);
  if (tutorialNext) tutorialNext.addEventListener("click", handleTutorialNext);
  if (tutorialModal) {
    tutorialModal.addEventListener("click", (event) => {
      if (event.target === tutorialModal) finishTutorial();
    });
  }
  settingsExport.addEventListener("click", handleSettingsExport);
  settingsImport.addEventListener("click", handleSettingsImport);
  if (legacyImportDetect) {
    legacyImportDetect.addEventListener("click", () => detectLegacyImportCandidates(true));
  }
  if (legacyImportRun) legacyImportRun.addEventListener("click", handleLegacyImport);
  settingsTestRyuu.addEventListener("click", () => handleSettingsKeyTest(false));
  settingsTestRyuuApi.addEventListener("click", () => handleSettingsKeyTest(true));
  autobackupProvider.addEventListener("change", syncAutoBackupFields);
  autobackupSave.addEventListener("click", handleAutoBackupSave);
  autobackupRun.addEventListener("click", handleAutoBackupRun);
  autobackupLoadRemotes.addEventListener("click", handleAutoBackupLoadRemotes);
  updateSourceFields();
  updateFixEmuFields();
  if (!invoke) {
    await loadLibrary();
    return;
  }
  const eventsReady = Promise.allSettled([
    initAddEvents(),
    initFixEvents(),
    initLumacoreEvents(),
    initQueueEvents(),
    initStoreEvents(),
    initOlderEvents(),
    initCloudEvents(),
    initToolsEvents(),
    initShellEvents(),
  ]);
  initTheme();
  initI18n();
  if (restoreCachedLibrary()) {
    populateFixGames();
    render();
    setStatus("Showing cached library — refreshing...");
  } else {
    renderHomeGames();
    updateQuickstartTarget();
  }
  refreshHome();
  const infoReady = refreshInfo();
  infoReady
    .then(() => loadLumacoreStatus())
    .catch((err) => console.debug("startup info failed", err));
  (async () => {
    await loadLibrary();
    await eventsReady;
    await takePendingLaunchRequest();
    scheduleIdleTask(refreshRecentFiles, 900);
    scheduleIdleTask(maybeAutoCheckUpdate, 1600);
    scheduleIdleTask(checkLuaFolderMigration, 12000);
  })();
}

init();
