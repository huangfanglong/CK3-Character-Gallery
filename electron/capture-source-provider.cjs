class CaptureSourceProvider {
  constructor(desktopCapturer) {
    this.desktopCapturer = desktopCapturer;
    this.sources = new Map();
    this.prewarmed = null;
    this.querySequence = 0;
  }

  async query(gameHwnd = '') {
    const sequence = ++this.querySequence;
    const thumbnailSize = gameHwnd ? { width: 0, height: 0 } : { width: 320, height: 180 };
    const sources = await this.desktopCapturer.getSources({ types: ['window'], thumbnailSize });
    const matching = sources.filter((source) => gameHwnd
      ? source.id.startsWith(`window:${gameHwnd}:`)
      : /crusader kings iii/i.test(source.name));
    /* Only the newest enumeration prunes old windows. An older concurrent result may
       still register its own sources so a consumed pre-warm can always be armed. */
    if (sequence === this.querySequence) this.sources.clear();
    return matching.map((source) => {
      this.sources.set(source.id, source);
      return { id: source.id, name: source.name, thumbnail: gameHwnd ? '' : source.thumbnail.toDataURL() };
    });
  }

  prewarm(gameHwnd, draftId = '') {
    if (this.prewarmed?.gameHwnd === gameHwnd && this.prewarmed.draftId === draftId) return this.prewarmed.promise;
    const entry = { gameHwnd, draftId, promise: this.query(gameHwnd) };
    this.prewarmed = entry;
    entry.promise.catch(() => {
      if (this.prewarmed === entry) this.prewarmed = null;
    });
    return entry.promise;
  }

  list(gameHwnd = '') {
    if (!gameHwnd || this.prewarmed?.gameHwnd !== gameHwnd) return this.query(gameHwnd);
    const entry = this.prewarmed;
    this.prewarmed = null;
    return entry.promise;
  }

  get(sourceId) {
    return this.sources.get(sourceId);
  }
}

module.exports = { CaptureSourceProvider };
