#![forbid(unsafe_code)]
//! Wire types shared by the hub and the WebAssembly UI: views over the registry, the
//! snapshot, WebSocket events and REST bodies. Pure data, no I/O, no clock.

mod alerts;
mod ambiances;
mod backup;
mod broker;
mod cameras;
mod cost;
mod dashboards;
mod energy;
mod events;
mod flow_labels;
mod flows;
mod groups;
mod health;
mod history;
mod home;
mod mobile;
mod network;
pub mod search;
mod setup;
mod snapshot;
mod solar;
mod sound;
mod stt;
mod supervisor;
pub mod system;
mod tts;
mod views;
mod virtual_entities;
mod weather;

pub use alerts::{AlertAction, AlertChannel, AlertSeverity, AlertView, parse_history};
pub use ambiances::{
    AMBIANCE_ICONS, ActionReport, Ambiance, AmbianceAction, AmbianceView, ApplyReport, Category,
    CategoryAction, CategoryPlan, ClimateAction, DeviceAction, FlowAction, FlowDo, Outcome,
    Problem, Target, already_there, category_members, commandable, is_valid_ambiance_id,
    plan_category, validate_ambiance,
};
pub use backup::{
    BackupDestination, BackupDone, BackupInput, BackupPart, BackupProgress, BackupState,
    BackupSummary, BackupView, FtpCheck, FtpInput, FtpSource, FtpStep, FtpView, LastBackup,
    RemoteBackup, RestoreErrorCode, RestoreFromFtp, RestoreProgress, RestoredZ2m,
};
pub use broker::{BrokerView, RotationView, SharedClient};
pub use cameras::{CameraInfo, CamerasView};
pub use cost::{CostAmounts, CostKwh, CostPer, CostRow, CostTotals, DayCost, EnergyCost};
pub use dashboards::{
    Dashboard, DashboardReorder, DashboardView, HOUSE_ID, HOUSE_NAME, MAX_CAMERAS, Span, Widget,
    WidgetConfig, WidgetKind, allowed_spans, decode_dashboard,
};
pub use energy::{energy_entities, energy_entity};
pub use events::{ApiError, CommandResponse, ConnectionStatus, OverridePatch, WsEvent};
pub use flow_labels::{FlowLabelsView, LabelEdit, LabelSwitchBody, LabelSwitchResult, SkippedFlow};
pub use flows::{
    FLOW_BUNDLE_FORMAT, FLOW_BUNDLE_VERSION, FlowBundle, FlowImportIssue, FlowImportReport,
    FlowView, FlowWriteOutcome, FlowsConfigView, RunStatus, RunView, SchedulePreview, StepOutcome,
    StepView, TriggerInfo,
};
pub use groups::{GroupMemberView, GroupSpec, GroupView};
pub use health::{
    DeviceHealth, DeviceProblem, HealthQuery, HealthReport, HealthThresholds, device_health,
};
pub use history::{
    DailyPer, EnergyKind, FieldTrack, GridDay, GridSlot, GridTotals, HistoryDaily, HistoryExtent,
    HistoryFields, HistoryRange, HistorySeries, HistoryToday, LastChange, LastChangeItem,
    TrackData,
};
pub use home::{EnergyView, HomeSettings, OffPeakDevice, OffPeakEntry, OffPeakWindow, PricePeriod};
pub use mobile::{MobileCode, MobileInput, MobileView};
pub use network::{NetworkWatchSpec, NetworkWatchView, WatchState, WatchStatus};
pub use setup::{
    ConfigProblem, DatabaseInput, DatabaseView, FrigateInput, FrigateView, GeoPlace,
    HomeAssistantInput, HomeAssistantView, Location, MqttInput, MqttView, NtfyInput, NtfySends,
    NtfyView, PushInput, PushView, Secret, SecretView, SetupStatus, SetupStep, SolcastInput,
    SolcastView, TestResult,
};
pub use snapshot::{Snapshot, area_views, device_views, entity_views, snapshot};
pub use solar::{
    SolarDay, SolarForecastDay, SolarHistory, SolarNow, SolarPeak, SolarPeriod, SolarSite,
    SolarSpan, SolarToday, SolarView,
};
pub use sound::{SoundSpeakReply, SoundSpeakRequest};
pub use stt::{NewSttKey, STT_MODEL_ID, SttKey, SttSettings, SttStatus};
pub use supervisor::{ProblemView, SupervisorSensitivity, SupervisorSettings, SupervisorView};
pub use system::{
    CpuView, DiskView, InternalsView, LogEntry, LogLevel, LogsView, MemView, NotifyInput,
    ReleaseCheckInput, ReleaseView, RestartView, ServiceState, ServiceView, StopKind,
    SystemService, SystemView, log_line,
};
pub use tts::{
    AvailableLanguage, DEFAULT_VOICE, DownloadRequest, DownloadView, EngineState, HouseRequest,
    InspectRequest, JobState, LanguageRequest, LanguageView, MAX_SPEECH_CHARS, ModelSource,
    ModelView, RepoListing, SpeechRequest, SpeechTicket, TokenInput, TtsStatus, UploadSession,
    VoiceSource, VoiceView, VoicesQuery, VoicesView, WeightFile,
};
pub use views::{
    AreaView, BridgeView, DeviceView, EntityView, IgnoredView, UpdateView, mask_secret,
};
pub use virtual_entities::{VirtualKind, VirtualSpec};
pub use weather::{
    WEATHER_DEVICE_NAME, WeatherCondition, WeatherCurrent, WeatherDay, WeatherPlace, WeatherToday,
    WeatherView, weather_entity_name,
};
