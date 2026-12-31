(() => {
  // Answers in place of Google's video ads kit: it says at once that there is no ad, and the
  // player goes on to the video.
  if (window.google?.ima?.VERSION) return;
  const names = (list) => Object.fromEntries(list.split(' ').map((name) => [name.toUpperCase(), name]));
  const AdEvent = class { constructor(type) { this.type = type; } getAd() { return null; } getAdData() { return {}; } stopImmediatePropagation() {} };
  AdEvent.Type = { ...names('allAdsCompleted click complete firstQuartile impression loaded log midpoint pause resume skip skippableStateChanged start started thirdQuartile userClose volumeChange volumeMuted adBreakReady adBuffering adCanPlay adMetadata adProgress interaction linearChanged paused resumed skipped viewable_impression expandedChanged durationChange'), CONTENT_PAUSE_REQUESTED: 'contentPauseRequested', CONTENT_RESUME_REQUESTED: 'contentResumeRequested', ALL_ADS_COMPLETED: 'allAdsCompleted' };
  const AdError = class extends Error {
    getErrorCode() { return 1009; } getInnerError() { return null; } getMessage() { return this.message; } getType() { return 'adLoadError'; } getVastErrorCode() { return 303; }
  };
  AdError.ErrorCode = { VIDEO_PLAY_ERROR: 400, VAST_NO_ADS_AFTER_WRAPPER: 303, UNKNOWN_ERROR: 900 };
  AdError.Type = { AD_LOAD: 'adLoadError', AD_PLAY: 'adPlayError' };
  const AdErrorEvent = class { constructor(error, about) { this.type = 'adError'; this.error = error; this.about = about; } getError() { return this.error; } getUserRequestContext() { return this.about; } };
  AdErrorEvent.Type = { AD_ERROR: 'adError' };
  const Source = class {
    constructor() { this.on = new Map(); }
    addEventListener(types, run, _, self) { for (const type of [types].flat()) this.on.set(type, [...(this.on.get(type) ?? []), [run, self]]); }
    removeEventListener(types, run) { for (const type of [types].flat()) this.on.set(type, (this.on.get(type) ?? []).filter(([r]) => r !== run)); }
    tell(event) { for (const [run, self] of this.on.get(event.type) ?? []) { try { (typeof run === 'function' ? run : run.handleEvent).call(self ?? this, event); } catch { /* theirs */ } } }
  };
  const loose = (Base = class {}) => class extends Base { constructor(...args) { super(...args); return new Proxy(this, { get: (from, name) => { if (name in from) { const v = from[name]; return typeof v === 'function' ? v.bind(from) : v; } return /^(set|is|get|clone|destroy|init|update|add)/.test(String(name)) ? () => undefined : undefined; } }); } };
  const Loader = class extends loose(Source) {
    contentComplete() {}
    requestAds(_, about) { setTimeout(() => this.tell(new AdErrorEvent(new AdError('No ads'), about)), 1); }
  };
  const settings = new (loose())();
  window.google = { ...window.google, ima: {
    VERSION: '3.0', AdDisplayContainer: loose(), AdError, AdErrorEvent, AdEvent, AdsLoader: Loader, AdsManager: loose(Source), AdsManagerLoadedEvent: { Type: { ADS_MANAGER_LOADED: 'adsManagerLoaded' } },
    AdsRenderingSettings: loose(), AdsRequest: loose(), ImaSdkSettings: Object.assign(loose(), { CompanionBackfillMode: { ALWAYS: 'always', ON_MASTER_AD: 'on_master_ad' }, VpaidMode: { DISABLED: 0, ENABLED: 1, INSECURE: 2 } }),
    CompanionAdSelectionSettings: Object.assign(loose(), { CreativeType: names('all flash image'), ResourceType: names('all html iframe static'), SizeCriteria: names('ignore selectExactMatch selectNearMatch') }),
    UiElements: { AD_ATTRIBUTION: 'adAttribution', COUNTDOWN: 'countdown' }, ViewMode: { FULLSCREEN: 'fullscreen', NORMAL: 'normal' }, OmidAccessMode: { FULL: 'full', LIMITED: 'limited' }, settings, dai: {}, secureSignals: { push() {} },
  } };
})();
