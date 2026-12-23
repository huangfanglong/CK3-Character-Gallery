const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { fileURLToPath, pathToFileURL } = require('node:url');
const { parseGIF, decompressFrames } = require('gifuct-js');
const { GIFEncoder, applyPalette, quantize } = require('gifenc');
const { validateCaptureVideo } = require('../electron/capture-video.cjs');

const electron = require('electron');
const debuggingPort = 10000 + Math.floor(Math.random() * 50000);
const smokeDataDirectory = fs.mkdtempSync(path.join(os.tmpdir(), 'ck3-renderer-smoke-'));
const smokeProfileDirectory = fs.mkdtempSync(path.join(os.tmpdir(), 'ck3-renderer-profile-'));
/* Another program can hold the archive while the app starts. A folder of the same name makes
   that read fail for real. */
const archiveFile = path.join(smokeDataDirectory, 'galleries.json');
fs.mkdirSync(archiveFile);
const electronEnvironment = { ...process.env, CK3_GALLERY_TEST_DATA_DIRECTORY: smokeDataDirectory };
delete electronEnvironment.ELECTRON_RUN_AS_NODE;
/* A profile of its own, so a gallery that is already open does not answer instead. */
const child = spawn(electron, ['.', `--remote-debugging-port=${debuggingPort}`, `--user-data-dir=${smokeProfileDirectory}`], {
  cwd: path.join(__dirname, '..'),
  env: electronEnvironment,
  stdio: 'ignore',
});
const { setTimeout: delay } = require('node:timers/promises');

function animatedGifFixture() {
  const gif = GIFEncoder();
  const colors = [[255, 0, 0, 255], [0, 0, 255, 255]];
  colors.forEach((color, index) => {
    const rgba = new Uint8Array(4 * 3 * 4);
    for (let offset = 0; offset < rgba.length; offset += 4) rgba.set(color, offset);
    const palette = quantize(rgba, 256);
    gif.writeFrame(applyPalette(rgba, palette), 4, 3, { palette, delay: index ? 120 : 80, repeat: 2 });
  });
  gif.finish();
  return Buffer.from(gif.bytes());
}

function arrayBufferFor(buffer) {
  return buffer.buffer.slice(buffer.byteOffset, buffer.byteOffset + buffer.byteLength);
}

function colorFidelity(source, decoded) {
  const channelAbsoluteError = [0, 0, 0];
  const channelBias = [0, 0, 0];
  let maximumError = 0;
  source.forEach((color, index) => color.forEach((value, channel) => {
    const difference = decoded[index][channel] - value;
    channelAbsoluteError[channel] += Math.abs(difference);
    channelBias[channel] += difference;
    maximumError = Math.max(maximumError, Math.abs(difference));
  }));
  return {
    meanAbsoluteError: channelAbsoluteError.reduce((sum, value) => sum + value, 0) / (source.length * 3),
    channelAbsoluteError: channelAbsoluteError.map((value) => value / source.length),
    channelBias: channelBias.map((value) => value / source.length),
    maximumError,
  };
}

function isCoherentLimitedColor(color) {
  if (color?.range !== 1) return false;
  return [1, 6].some((value) => color.matrix === value && color.transfer === value && color.primaries === value);
}

/* Windows can hold the profile for a moment after the app has ended. rmSync would not wait. */
async function cleanup() {
  if (process.platform === 'win32') spawnSync('taskkill', ['/pid', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
  else child.kill();
  for (const directory of [smokeDataDirectory, smokeProfileDirectory]) {
    try { await fs.promises.rm(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch {}
  }
}

async function getPage() {
  for (let index = 0; index < 40; index += 1) {
    try {
      const pages = await fetch(`http://127.0.0.1:${debuggingPort}/json`).then((response) => response.json());
      if (pages[0]) return pages[0];
    } catch {}
    await delay(250);
  }
  throw new Error('Electron page was not available.');
}

async function main() {
  if (!isCoherentLimitedColor({ matrix: 6, transfer: 6, primaries: 6, range: 1 })) throw new Error('SMPTE 170M limited-range metadata should be accepted.');
  if (isCoherentLimitedColor({ matrix: 1, transfer: 6, primaries: 1, range: 1 })) throw new Error('Mixed color metadata should be rejected.');
  if (isCoherentLimitedColor({ matrix: 1, transfer: 1, primaries: 1, range: 2 })) throw new Error('Full-range metadata should be rejected.');
  const page = await getPage();
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true });
    socket.addEventListener('error', reject, { once: true });
  });
  let commandId = 0;
  const command = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++commandId;
    let settled = false;
    const timeout = setTimeout(() => finish(new Error(`Timed out during Electron DevTools command ${method}.`)), 15_000);
    const cleanupCommand = () => {
      clearTimeout(timeout);
      socket.removeEventListener('message', onMessage);
      socket.removeEventListener('error', onError);
      socket.removeEventListener('close', onClose);
    };
    const finish = (error, value) => {
      if (settled) return;
      settled = true;
      cleanupCommand();
      if (error) reject(error);
      else resolve(value);
    };
    const onMessage = (event) => {
      let payload;
      try { payload = JSON.parse(event.data); }
      catch (error) { finish(error); return; }
      if (payload.id !== id) return;
      payload.error ? finish(new Error(payload.error.message)) : finish(null, payload.result);
    };
    const onError = () => finish(new Error(`The Electron DevTools socket failed during ${method}.`));
    const onClose = () => finish(new Error(`The Electron DevTools socket closed during ${method}.`));
    socket.addEventListener('message', onMessage);
    socket.addEventListener('error', onError);
    socket.addEventListener('close', onClose);
    try { socket.send(JSON.stringify({ id, method, params })); }
    catch (error) { finish(error); }
  });
  const evaluate = async (expression) => {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      try {
        const response = await command('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
        if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description || response.exceptionDetails.text || 'Renderer evaluation failed.');
        return response.result.value;
      } catch (error) {
        if (attempt || !/Promise was collected/.test(error.message)) throw error;
      }
    }
  };
  const describeLibrary = "({ready:state.libraryReady,heading:document.querySelector('.empty-results h2')?.textContent||'',retry:Boolean(document.querySelector('.empty-results [data-action=open-library]')),sample:Boolean(document.querySelector('.preview-banner'))||state.galleries.some(gallery=>gallery.name===window.demoLibrary.name),cards:document.querySelectorAll('.character-card').length,dockSyncs:window.__smokeDockSyncs})";
  const mustBeClosed = (library, reason) => {
    if (library.ready || !library.heading.includes('could not be opened') || !library.retry || library.sample || library.cards) throw new Error(`${reason} did not end in a clear message (${JSON.stringify(library)}).`);
  };
  /* Waits as long as a slow computer needs. If the app does not get there, the next check says why. */
  const until = async (condition) => {
    const deadline = Date.now() + 15_000;
    while (!await evaluate(`Boolean(${condition})`).catch(() => false) && Date.now() < deadline) await delay(25);
  };
  const foregroundPage = () => command('Page.bringToFront');
  await foregroundPage();
  await command('Emulation.setFocusEmulationEnabled', { enabled: true });
  await command('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
  await until('state.libraryError || state.libraryReady');
  mustBeClosed(JSON.parse(await evaluate(`JSON.stringify(${describeLibrary})`)), 'An archive in use at the start');
  fs.rmdirSync(archiveFile);
  fs.writeFileSync(archiveFile, '{ "broken": ');
  await evaluate("document.querySelector('[data-action=open-library]').click()");
  await until("document.querySelector('.live-link-consent')");
  const firstLaunchConsent = JSON.parse(await evaluate("JSON.stringify({dialog:Boolean(document.querySelector('.live-link-consent[role=dialog]')),pending:state.liveLinkConsentPending,decision:state.gameDockPreferences.liveLink.decision,enabled:state.gameDockPreferences.liveLink.enabled,focus:document.activeElement?.dataset.action,title:document.querySelector('#live-link-title')?.textContent,permissions:document.querySelector('.live-link-permissions')?.textContent})"));
  if (!firstLaunchConsent.dialog || !firstLaunchConsent.pending || firstLaunchConsent.decision !== 'undecided' || firstLaunchConsent.enabled || firstLaunchConsent.focus !== 'live-link-accept' || !firstLaunchConsent.title) throw new Error(`First launch did not present focused Live Game Link consent (${JSON.stringify(firstLaunchConsent)}).`);
  if (!/once a second.*reads the game’s memory/.test(firstLaunchConsent.permissions) || !/Writes only when you choose Apply or Undo/.test(firstLaunchConsent.permissions)) throw new Error(`The consent dialog does not say how CK3 is accessed (${firstLaunchConsent.permissions}).`);
  const guardedConsent = JSON.parse(await evaluate("(()=>{document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));document.dispatchEvent(new KeyboardEvent('keydown',{key:'n',ctrlKey:true,bubbles:true,cancelable:true}));document.querySelector('[data-menu=file]').click();document.querySelector('.main-content').click();return JSON.stringify({consent:Boolean(document.querySelector('.live-link-consent')),pending:state.liveLinkConsentPending,newCharacter:Boolean(document.querySelector('#modal-name')),menu:state.activeMenu,decision:state.gameDockPreferences.liveLink.decision});})()"));
  if (!guardedConsent.consent || !guardedConsent.pending || guardedConsent.newCharacter || guardedConsent.menu || guardedConsent.decision !== 'undecided') throw new Error(`Consent was bypassed by Escape, Ctrl+N, or outside interaction (${JSON.stringify(guardedConsent)}).`);
  await evaluate("(()=>{const button=document.querySelector('[data-action=live-link-decline]');button.focus();button.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));})()");
  await until('!state.liveLinkConsentPending');
  const declinedConsent = JSON.parse(await evaluate("JSON.stringify({dialog:Boolean(document.querySelector('.live-link-consent')),pending:state.liveLinkConsentPending,preferences:state.gameDockPreferences.liveLink})"));
  const persistedDecline = await evaluate("window.galleryDesktop.getGameDockPreferences().then(preferences=>preferences.liveLink)");
  if (declinedConsent.dialog || declinedConsent.pending || declinedConsent.preferences.decision !== 'declined' || declinedConsent.preferences.enabled || persistedDecline.decision !== 'declined' || persistedDecline.enabled) throw new Error(`Declining first-run consent was not remembered (${JSON.stringify({ ...declinedConsent, persistedDecline })}).`);
  await evaluate("document.querySelector('[data-menu=file]').click()");
  const fileToggle = await evaluate("document.querySelector('.chrome-menu [data-action=toggle-live-link]')?.textContent.trim()");
  if (fileToggle !== 'Live Game Link: Off') throw new Error(`File menu did not expose the disabled Live Game Link setting (${fileToggle}).`);
  await evaluate("document.querySelector('.chrome-menu [data-action=toggle-live-link]').click()");
  await until('state.gameDockPreferences.liveLink.enabled');
  const enabledConsent = JSON.parse(await evaluate("JSON.stringify({dialog:Boolean(document.querySelector('.live-link-consent')),pending:state.liveLinkConsentPending,preferences:state.gameDockPreferences.liveLink,label:(document.querySelector('[data-menu=file]').click(),document.querySelector('.chrome-menu [data-action=toggle-live-link]')?.textContent.trim())})"));
  if (enabledConsent.dialog || enabledConsent.pending || enabledConsent.preferences.decision !== 'enabled' || !enabledConsent.preferences.enabled || enabledConsent.label !== 'Live Game Link: On') throw new Error(`File toggle re-prompted or failed to enable Live Game Link (${JSON.stringify(enabledConsent)}).`);
  await evaluate("document.querySelector('.chrome-menu [data-action=toggle-live-link]').click()");
  await until('!state.gameDockPreferences.liveLink.enabled');
  const disabledAgain = JSON.parse(await evaluate("JSON.stringify({dialog:Boolean(document.querySelector('.live-link-consent')),preferences:state.gameDockPreferences.liveLink})"));
  if (disabledAgain.dialog || disabledAgain.preferences.decision !== 'enabled' || disabledAgain.preferences.enabled) throw new Error(`File toggle did not disable Live Game Link without another consent prompt (${JSON.stringify(disabledAgain)}).`);
  const templateEscapeState = JSON.parse(await evaluate(`(()=>{const previousCapture=state.captureSession;const previousModal=state.modal;state.captureSession={sources:[{id:'source" data-smoke-xss="source',name:'<img data-smoke-xss="name" src=x>',thumbnail:'x" onerror="window.__smokeTemplateXss=1'}],selectedSourceId:'',phase:'select-source',shortcut:'CommandOrControl+Alt+G',loopSearchSeconds:5,error:'',galleryName:state.activeGallery,characterId:''};renderLiveCaptureModal();const image=document.querySelector('.capture-source img');const result={onerror:image?.hasAttribute('onerror'),injected:document.querySelectorAll('[data-smoke-xss]').length,name:document.querySelector('.capture-source span')?.textContent};state.captureSession=previousCapture;state.modal=previousModal;render('modal');return JSON.stringify(result)})()`));
  if (templateEscapeState.onerror !== false || templateEscapeState.injected || templateEscapeState.name !== '<img data-smoke-xss="name" src=x>') throw new Error(`Capture-source templates did not escape hostile attributes and markup (${JSON.stringify(templateEscapeState)}).`);
  await evaluate("window.__smokeVideoFrameCallback=HTMLVideoElement.prototype.requestVideoFrameCallback;HTMLVideoElement.prototype.requestVideoFrameCallback=function(callback){return setTimeout(()=>callback(performance.now(),{}),250)}");
  const sourceColors = [[207, 130, 94], [139, 164, 150], [41, 44, 48], [229, 206, 159]];
  const webCodecsCapture = JSON.parse(await evaluate(`(async()=>{try{const colors=[[207,130,94],[139,164,150],[41,44,48],[229,206,159]];const canvas=document.createElement('canvas');canvas.width=450;canvas.height=450;const context=canvas.getContext('2d');colors.forEach((color,index)=>{context.fillStyle='rgb('+color.join(',')+')';context.fillRect((index%2)*225,Math.floor(index/2)*225,225,225)});const encoder=await createLiveCaptureEncoder();for(let frame=0;frame<30;frame+=1){while(!encoder.hasCapacity)await new Promise(resolve=>setTimeout(resolve,1));encoder.encode(canvas,frame*33333,frame)}const buffer=await encoder.finalize();const video=document.createElement('video');video.muted=true;video.playsInline=true;video.style.cssText='position:fixed;left:-500px;top:0;width:450px;height:450px';document.body.append(video);video.src=URL.createObjectURL(new Blob([buffer],{type:'video/webm'}));await Promise.race([new Promise((resolve,reject)=>{video.addEventListener('loadeddata',resolve,{once:true});video.addEventListener('error',()=>reject(new Error('WebCodecs WebM decode error')),{once:true})}),new Promise((_,reject)=>setTimeout(()=>reject(new Error('WebCodecs WebM loadeddata timeout')),5000))]);const presented=new Promise((resolve,reject)=>{const timeout=setTimeout(()=>reject(new Error('WebCodecs WebM presentation timeout')),5000);video.requestVideoFrameCallback(()=>{clearTimeout(timeout);resolve()})});await video.play();await presented;video.pause();const decoded=document.createElement('canvas');decoded.width=450;decoded.height=450;const decodedContext=decoded.getContext('2d',{willReadFrequently:true});decodedContext.drawImage(video,0,0);const pixels=colors.map((_,index)=>Array.from(decodedContext.getImageData((index%2)*225+112,Math.floor(index/2)*225+112,1,1).data.slice(0,3)));const error=colors.reduce((total,color,index)=>total+color.reduce((sum,value,channel)=>sum+Math.abs(value-pixels[index][channel]),0),0)/colors.length;URL.revokeObjectURL(video.src);video.remove();const data=new Uint8Array(buffer);let binary='';data.forEach(byte=>{binary+=String.fromCharCode(byte)});return JSON.stringify({ok:true,bytes:data.length,error,pixels,payload:btoa(binary)})}catch(error){return JSON.stringify({ok:false,error:error.message,stack:error.stack})}})()`));
  const fidelity = webCodecsCapture.ok ? colorFidelity(sourceColors, webCodecsCapture.pixels) : null;
  if (!webCodecsCapture.ok || fidelity.meanAbsoluteError > 4 || fidelity.channelAbsoluteError.some((value) => value > 6) || fidelity.channelBias.some((value) => Math.abs(value) > 6) || fidelity.maximumError > 12) throw new Error(`WebCodecs capture did not preserve source colors (${JSON.stringify({ capture: webCodecsCapture, fidelity })}).`);
  const webCodecsTrack = validateCaptureVideo(arrayBufferFor(Buffer.from(webCodecsCapture.payload, 'base64')));
  await evaluate("HTMLVideoElement.prototype.requestVideoFrameCallback=window.__smokeVideoFrameCallback;delete window.__smokeVideoFrameCallback");
  if (!isCoherentLimitedColor(webCodecsTrack.color)) throw new Error(`WebCodecs capture declared inconsistent color metadata (${JSON.stringify(webCodecsTrack)}).`);
  console.log(`WebCodecs VP9 color fidelity: ${JSON.stringify(fidelity)} (${JSON.stringify(webCodecsTrack.color)})`);
  const encoderBenchmark = JSON.parse(await evaluate(`(async()=>{const canvas=document.createElement('canvas');canvas.width=450;canvas.height=450;const context=canvas.getContext('2d');const encoder=await createLiveCaptureEncoder();let maximumQueue=0;const started=performance.now();for(let frame=0;frame<300;frame+=1){while(!encoder.hasCapacity)await new Promise(resolve=>setTimeout(resolve,1));context.fillStyle='rgb('+(frame%256)+',96,128)';context.fillRect(0,0,8,8);encoder.encode(canvas,frame*33333,frame);maximumQueue=Math.max(maximumQueue,encoder.encodeQueueSize)}const buffer=await encoder.finalize();return JSON.stringify({elapsed:performance.now()-started,bytes:buffer.byteLength,maximumQueue})})()`));
  if (encoderBenchmark.elapsed > 10_000 || encoderBenchmark.maximumQueue > 4) throw new Error(`WebCodecs capture exceeded its performance budget (${JSON.stringify(encoderBenchmark)}).`);
  console.log(`WebCodecs encoded 300 frames in ${Math.round(encoderBenchmark.elapsed)}ms with queue <= ${encoderBenchmark.maximumQueue}.`);
  const loadedArchive = await evaluate('window.galleryDesktop.load()');
  const rendererDataDirectory = path.resolve(loadedArchive.dataDirectory);
  if (rendererDataDirectory.toLowerCase() !== path.resolve(smokeDataDirectory).toLowerCase()) throw new Error(`Renderer smoke test did not use its isolated temporary archive (expected ${smokeDataDirectory}, received ${rendererDataDirectory}).`);
  if (!fs.readdirSync(smokeDataDirectory).some((entry) => /^galleries\.json\.corrupt-\d+$/.test(entry))) throw new Error('Corrupted archive was not backed up before recovery.');
  if (!loadedArchive.warning?.includes('recovery copy')) throw new Error('Corrupted archive recovery warning was not returned to the renderer.');
  const recoveryWarning = await evaluate("state.startupWarning || document.querySelector('.archive-warning')?.textContent || ''");
  if (!recoveryWarning.includes('recovery copy')) throw new Error(`Corrupted archive recovery warning was not surfaced (warning: ${recoveryWarning || 'none'}).`);
  const previewImportFolder = path.join(smokeDataDirectory, 'import-fixture');
  fs.mkdirSync(previewImportFolder, { recursive: true });
  fs.writeFileSync(path.join(previewImportFolder, 'characters.json'), JSON.stringify([{ id: 'imported-fixture', name: 'Imported Record', images: [], dna: '', tags: [] }]));
  fs.writeFileSync(path.join(previewImportFolder, 'gallery.json'), JSON.stringify({ formatVersion: 3, name: 'Imported First Run' }));
  const firstRunWrites = JSON.parse(await evaluate(`(async()=>{
    const wait=async(text)=>{const deadline=Date.now()+5000;while(!document.querySelector('.toast.success')?.textContent.includes(text)){if(Date.now()>=deadline)throw new Error('Timed out waiting for '+text);await new Promise(resolve=>setTimeout(resolve,25));}};
    const results={};
    showCharacterModal();document.querySelector('#modal-name').value='First Run Record';document.querySelector('[data-action=create-character]').click();await wait('Record created');
    results.created={preview:state.preview,names:state.galleries.map(gallery=>gallery.name),records:state.galleries.map(gallery=>gallery.characters.map(character=>character.name)),active:state.activeGallery};
    const preview=()=>{state.previewArchive=[{name:'Default',characters:[]},{name:'Empty Keep',characters:[]}];state.galleries=[{name:window.demoLibrary.name,characters:window.demoLibrary.characters.map(character=>({...character,images:[]}))}];state.preview=true;state.activeGallery=window.demoLibrary.name;resetSelection();render();};
    preview();showGalleryModal();document.querySelector('#modal-gallery-name').value='First Collection';document.querySelector('[data-action=create-gallery]').click();await wait('Collection created');
    results.collection={preview:state.preview,names:state.galleries.map(gallery=>gallery.name)};
    preview();showImportModal(${JSON.stringify(previewImportFolder)},'Imported First Run');const importButton=document.querySelector('[data-action=create-import]');importButton.click();importButton.click();await wait('Collection imported');
    results.imported={preview:state.preview,names:state.galleries.map(gallery=>gallery.name),records:state.galleries.map(gallery=>gallery.characters.map(character=>character.name))};
    results.saved=(await window.galleryDesktop.load()).galleries.map(gallery=>({name:gallery.name,records:gallery.characters.map(character=>character.name)}));
    return JSON.stringify(results);
  })()`));
  if (firstRunWrites.created.preview || firstRunWrites.created.names.join(',') !== 'Default' || firstRunWrites.created.records.flat().join(',') !== 'First Run Record') throw new Error(`First character creation did not leave preview cleanly (${JSON.stringify(firstRunWrites.created)}).`);
  if (firstRunWrites.collection.names.join(',') !== 'Default,Empty Keep,First Collection') throw new Error(`First collection creation discarded real empty collections or imported demo data (${JSON.stringify(firstRunWrites.collection)}).`);
  if (firstRunWrites.imported.names.join(',') !== 'Default,Empty Keep,Imported First Run' || firstRunWrites.imported.records.flat().includes('Demo')) throw new Error(`First import did not use the real empty archive (${JSON.stringify(firstRunWrites.imported)}).`);
  if (firstRunWrites.saved.map((gallery) => gallery.name).join(',') !== 'Default,Empty Keep,Imported First Run' || firstRunWrites.saved.some((gallery) => gallery.name === 'The Court of Oddities')) throw new Error(`Preview writes persisted the wrong archive (${JSON.stringify(firstRunWrites.saved)}).`);
  /* Leaving the preview after making the first record saves an archive without that record, so its recovery copy must go too. */
  const firstRunRecovery = JSON.parse(await evaluate("JSON.stringify({warning:state.startupWarning,banner:Boolean(document.querySelector('.archive-warning'))})"));
  if (fs.readdirSync(smokeDataDirectory).some((entry) => entry.startsWith('galleries.json.corrupt-')) || firstRunRecovery.warning || firstRunRecovery.banner) throw new Error(`A save that removed an earlier record kept its recovery copy (${JSON.stringify(firstRunRecovery)}).`);
  await evaluate('state.preview=false');
  const storedFavorites = JSON.parse(await evaluate(`(()=>{const key='ck3-favorites';const original=localStorage.getItem(key);let result;try{localStorage.setItem(key,'{ malformed');const malformed=[...readStoredFavorites()];localStorage.setItem(key,JSON.stringify(['kept',17,null,false,'also-kept']));const mixed=[...readStoredFavorites()];result={malformed,mixed};}finally{if(original===null)localStorage.removeItem(key);else localStorage.setItem(key,original);}return JSON.stringify({...result,restored:localStorage.getItem(key)===original});})()`));
  if (storedFavorites.malformed.length || storedFavorites.mixed.join(',') !== 'kept,also-kept' || !storedFavorites.restored) throw new Error(`Stored favorites were not parsed defensively (${JSON.stringify(storedFavorites)}).`);
  /* The same for an archive with records. Whatever the user does next, they must survive. */
  const archiveText = fs.readFileSync(archiveFile, 'utf8');
  const openAgain = (prepare) => evaluate(`(async()=>{const original={normalizedCharacter,syncGameDockLibrary};window.__smokeDockSyncs=0;syncGameDockLibrary=()=>{window.__smokeDockSyncs+=1;};${prepare}try{state.libraryReady=false;await openLibrary();return JSON.stringify(${describeLibrary});}finally{({normalizedCharacter,syncGameDockLibrary}=original);}})()`).then(JSON.parse);
  fs.rmSync(archiveFile);
  fs.mkdirSync(archiveFile);
  const unreadable = await openAgain('');
  mustBeClosed(unreadable, 'An unreadable archive');
  if (unreadable.dockSyncs) throw new Error('The dock was told that every collection is gone and would forget its destination.');
  fs.rmdirSync(archiveFile);
  fs.writeFileSync(archiveFile, archiveText);
  mustBeClosed(await openAgain("normalizedCharacter=()=>{throw new TypeError('synthetic odd record');};"), 'A record that cannot be shown');
  const refused = JSON.parse(await evaluate(`(async()=>{
    const created=await createCharacterRecord({name:'Would replace the archive'}).then(()=>'created',error=>error.message);
    await saveLibraryWithToast();
    return JSON.stringify({created,toast:document.querySelector('.toast')?.textContent||'',characters:state.galleries.flatMap(gallery=>gallery.characters).length});
  })()`));
  if (!refused.created.includes('could not be saved') || !refused.toast.includes('Nothing was saved') || refused.characters) throw new Error(`A gallery without its archive accepted a change (${JSON.stringify(refused)}).`);
  if (fs.readFileSync(archiveFile, 'utf8') !== archiveText) throw new Error('A gallery that never opened its archive has replaced it.');
  const reopened = JSON.parse(await evaluate(`(async()=>{
    const sync=syncGameDockLibrary;window.__smokeDockSyncs=0;syncGameDockLibrary=()=>{window.__smokeDockSyncs+=1;return sync();};
    const retry=document.querySelector('[data-action=open-library]');retry.click();retry.click();
    const deadline=Date.now()+5000;while(!state.libraryReady&&Date.now()<deadline)await new Promise(resolve=>setTimeout(resolve,20));
    await new Promise(resolve=>setTimeout(resolve,150));
    const records=state.galleries.map(gallery=>gallery.name+':'+gallery.characters.map(character=>character.name)).join(' ');
    state.galleries[0].name='Unsaved change';await openLibrary();const keptChange=state.galleries[0].name==='Unsaved change';state.galleries[0].name='Default';
    syncGameDockLibrary=sync;state.activeGallery='Imported First Run';render();
    return JSON.stringify({...${describeLibrary},preview:state.preview,records,keptChange});
  })()`));
  if (!reopened.ready || reopened.preview || reopened.heading || reopened.cards !== 1 || reopened.records !== 'Default: Empty Keep: Imported First Run:Imported Record') throw new Error(`Try again did not bring the archive back (${JSON.stringify(reopened)}).`);
  if (reopened.dockSyncs !== 1 || !reopened.keptChange) throw new Error(`An open gallery loaded its archive again and could drop unsaved changes (${JSON.stringify(reopened)}).`);
  fs.writeFileSync(archiveFile, '[]');
  const firstOfAll = await evaluate(`(async()=>{state.libraryReady=false;await openLibrary();const sample=state.preview;await createCharacterRecord({name:'First of all',select:false});return sample&&document.querySelector('.card-grid').textContent.includes('First of all');})()`);
  if (!firstOfAll || !fs.readFileSync(archiveFile, 'utf8').includes('First of all')) throw new Error('The first character of an empty archive was not kept.');
  fs.rmSync(smokeDataDirectory, { recursive: true, force: true });
  fs.writeFileSync(smokeDataDirectory, 'blocked archive directory');
  if ((await evaluate('saveLibrary()')) !== false) throw new Error('Archive save failure was not reported to the renderer.');
  if (!(await evaluate("Boolean(document.querySelector('.toast.info')?.textContent.trim())"))) throw new Error('Archive save failure did not surface a user warning.');
  fs.rmSync(smokeDataDirectory, { force: true });
  fs.mkdirSync(smokeDataDirectory, { recursive: true });
  const animatedGif = animatedGifFixture();
  const animatedGifDataUrl = `data:image/gif;base64,${animatedGif.toString('base64')}`;
  const cardCount = await evaluate("document.querySelectorAll('.character-card').length");
  if (cardCount < 1) throw new Error('Expected at least one archive card.');
  if (await evaluate("Boolean(document.querySelector('.top-actions .avatar'))")) throw new Error('Redundant account avatar remained in the archive toolbar.');
  const emptyInspector = JSON.parse(await evaluate("JSON.stringify({heading:document.querySelector('.empty-inspector h2')?.textContent||'',text:document.querySelector('.empty-inspector')?.textContent||'',action:document.querySelector('.empty-inspector [data-action=new-character]')?.textContent.trim()||'',sidebarImport:document.querySelector('.sidebar-bottom [data-action=import]')?.textContent.trim()||''})"));
  if (emptyInspector.heading || emptyInspector.text.includes('Study a character')) throw new Error('Empty inspector retained the Study a character heading.');
  if (!emptyInspector.action.includes('New character')) throw new Error('Empty inspector did not use the New character action label.');
  if (!emptyInspector.sidebarImport.includes('Import collection')) throw new Error('Sidebar retained the inconsistent Import gallery label.');
  await evaluate("(()=>{state.preview=false;state.galleries=[{name:'Smoke Archive',characters:[{id:'smoke-base-a',name:'Smoke Base A',title:'',images:[],dna:'base dna',tags:['base'],created:1,modified:1},{id:'smoke-base-b',name:'Smoke Base B',title:'',images:[],dna:'',tags:['base'],created:2,modified:2}]}];state.activeGallery='Smoke Archive';state.activeId=null;state.focusContext='character';state.selectedVariantIndex=null;state.query='';clearFilters(false);state.filterPanelOpen=false;state.sort='recent';state.view='cards';saveLibrary=async()=>{window.__smokeSaveCount=(window.__smokeSaveCount||0)+1;return true;};render();})()");
  if ((await evaluate("document.querySelector('.archive-heading h1')?.textContent")) !== 'Smoke Archive') throw new Error('Archive heading did not show the active collection name.');
  const selectShownState = JSON.parse(await evaluate(`(()=>{
    const gallery=getGallery();const original=gallery.characters;
    gallery.characters=Array.from({length:120},(_,index)=>({id:'select-'+index,name:(index%2?'Other ':'Match ')+index,images:[],dna:'',tags:[],created:index,modified:index}));
    state.sort='custom';state.query='Match';state.visibleLimit=48;startBatchSelection();selectAllVisibleCharacters();
    const selected=[...state.selectedCharacterIds];const rendered=[...document.querySelectorAll('.character-card')].map(card=>card.dataset.characterId);
    const first={count:selected.length,allRendered:selected.every(id=>rendered.includes(id)),rendered:rendered.length};
    selectAllVisibleCharacters();const cleared=state.selectedCharacterIds.size;
    gallery.characters=original;state.query='';state.visibleLimit=48;cancelBatchSelection(false);render();
    return JSON.stringify({first,cleared});
  })()`));
  if (selectShownState.first.count !== 48 || selectShownState.first.rendered !== 48 || !selectShownState.first.allRendered || selectShownState.cleared !== 0) throw new Error(`Select shown did not stay within the rendered filtered page or toggle off (${JSON.stringify(selectShownState)}).`);
  const inlineEditorState = JSON.parse(await evaluate("(()=>{document.querySelector('[data-action=edit-gallery-title]').click();const input=document.querySelector('#gallery-name-input');return JSON.stringify({present:Boolean(input),focused:document.activeElement===input,value:input?.value,caretAtEnd:input?.selectionStart===input.value.length&&input?.selectionEnd===input.value.length,hint:document.querySelector('#gallery-rename-hint')?.textContent,modal:Boolean(state.modal)});})()"));
  if (!inlineEditorState.present || !inlineEditorState.focused || inlineEditorState.value !== 'Smoke Archive' || !inlineEditorState.caretAtEnd || !inlineEditorState.hint.includes('click elsewhere') || inlineEditorState.modal) throw new Error(`Collection heading did not open a seamless caret-only inline editor (${JSON.stringify(inlineEditorState)}).`);
  const inlineEditorStyle = JSON.parse(await evaluate("(()=>{const style=getComputedStyle(document.querySelector('#gallery-name-input'));return JSON.stringify({background:style.backgroundColor,border:style.borderTopWidth,padding:style.padding,shadow:style.boxShadow,cursor:style.cursor});})()"));
  if (inlineEditorStyle.background !== 'rgba(0, 0, 0, 0)' || inlineEditorStyle.border !== '0px' || inlineEditorStyle.padding !== '0px' || inlineEditorStyle.shadow !== 'none' || inlineEditorStyle.cursor !== 'text') throw new Error(`Inline collection editing was not visually seamless (${JSON.stringify(inlineEditorStyle)}).`);
  await evaluate("(()=>{const input=document.querySelector('#gallery-name-input');input.value='Smoke Archive Enter';input.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));})()");
  await delay(30);
  const inlineEnterState = JSON.parse(await evaluate("JSON.stringify({name:state.activeGallery,stored:state.galleries[0].name,heading:document.querySelector('.archive-heading h1')?.textContent,sidebar:Boolean(document.querySelector('[data-gallery=\"Smoke Archive Enter\"]')),editing:Boolean(document.querySelector('#gallery-name-input')),focus:document.activeElement?.dataset.action,saves:window.__smokeSaveCount||0})"));
  if (inlineEnterState.name !== 'Smoke Archive Enter' || inlineEnterState.stored !== 'Smoke Archive Enter' || inlineEnterState.heading !== 'Smoke Archive Enter' || !inlineEnterState.sidebar || inlineEnterState.editing || inlineEnterState.focus !== 'edit-gallery-title' || inlineEnterState.saves !== 1) throw new Error(`Enter did not save and dismiss the inline collection editor (${JSON.stringify(inlineEnterState)}).`);
  await evaluate("(()=>{document.querySelector('[data-action=edit-gallery-title]').click();const input=document.querySelector('#gallery-name-input');input.value='Smoke Archive';document.querySelector('#collection-search-input').focus();})()");
  await delay(30);
  const inlineBlurState = JSON.parse(await evaluate("JSON.stringify({name:state.activeGallery,heading:document.querySelector('.archive-heading h1')?.textContent,editing:Boolean(document.querySelector('#gallery-name-input')),focus:document.activeElement?.id,saves:window.__smokeSaveCount||0})"));
  if (inlineBlurState.name !== 'Smoke Archive' || inlineBlurState.heading !== 'Smoke Archive' || inlineBlurState.editing || inlineBlurState.focus !== 'collection-search-input' || inlineBlurState.saves !== 2) throw new Error(`Moving focus elsewhere did not save without stealing focus (${JSON.stringify(inlineBlurState)}).`);
  await evaluate("(()=>{document.querySelector('[data-action=edit-gallery-title]').click();const input=document.querySelector('#gallery-name-input');input.value='Discarded name';input.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));})()");
  await delay(30);
  const inlineEscapeState = JSON.parse(await evaluate("JSON.stringify({name:state.activeGallery,editing:Boolean(document.querySelector('#gallery-name-input')),focus:document.activeElement?.dataset.action,saves:window.__smokeSaveCount||0})"));
  if (inlineEscapeState.name !== 'Smoke Archive' || inlineEscapeState.editing || inlineEscapeState.focus !== 'edit-gallery-title' || inlineEscapeState.saves !== 2) throw new Error(`Escape did not cancel inline collection renaming (${JSON.stringify(inlineEscapeState)}).`);
  await evaluate("(()=>{document.querySelector('[data-action=edit-gallery-title]').click();const input=document.querySelector('#gallery-name-input');input.value='   ';input.blur();})()");
  const emptyInlineName = JSON.parse(await evaluate("JSON.stringify({name:state.activeGallery,editing:Boolean(document.querySelector('#gallery-name-input')),focused:document.activeElement?.id==='gallery-name-input',warning:document.querySelector('.toast.info')?.textContent,saves:window.__smokeSaveCount||0})"));
  if (emptyInlineName.name !== 'Smoke Archive' || !emptyInlineName.editing || !emptyInlineName.focused || !emptyInlineName.warning.includes('cannot be empty') || emptyInlineName.saves !== 2) throw new Error(`Empty inline collection names were not rejected safely (${JSON.stringify(emptyInlineName)}).`);
  await evaluate("document.querySelector('#gallery-name-input').dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}))");
  if (!(await evaluate("Boolean(document.querySelector('.command-dock #search-input'))"))) throw new Error('Optical command dock did not contain archive search.');
  await evaluate("state.galleries.push({name:'Comparison Archive',characters:[{id:'compare-c',name:'Compare C',title:'Third',images:['c1.png','c2.png'],dna:'shared\\nthird',tags:[],created:3,modified:3},{id:'compare-d',name:'Compare D',title:'Fourth',images:['d1.png'],dna:'shared\\nfourth',tags:[],created:4,modified:4},{id:'compare-e',name:'Compare E',title:'Fifth',images:['e1.png'],dna:'shared\\nfifth',tags:[],created:5,modified:5}]});activateAllCharacters();render()");
  await evaluate("document.querySelector('[data-character-id=smoke-base-a]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-context-action=compare]').click()");
  const firstComparison = JSON.parse(await evaluate("JSON.stringify({ids:state.comparisonIds,expanded:state.comparisonExpanded,collapsed:document.querySelector('.comparison-tray')?.classList.contains('collapsed'),disabled:document.querySelector('[data-action=expand-comparison]')?.disabled,gallery:state.activeGallery,all:state.allGalleries,padded:document.querySelector('.main-content').classList.contains('has-comparison'),overlay:Boolean(document.querySelector('.quick-overlay')),active:state.activeId})"));
  if (firstComparison.ids.join(',') !== 'smoke-base-a' || firstComparison.expanded || !firstComparison.collapsed || !firstComparison.disabled || firstComparison.gallery !== 'Smoke Archive' || !firstComparison.all || !firstComparison.padded || firstComparison.overlay || firstComparison.active) throw new Error(`The first comparison record did not produce a collection-safe collapsed tray (${JSON.stringify(firstComparison)}).`);
  await evaluate("document.querySelector('[data-character-id=compare-c]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-context-action=compare]').click()");
  const secondComparison = JSON.parse(await evaluate("JSON.stringify({ids:state.comparisonIds,expanded:state.comparisonExpanded,cards:document.querySelectorAll('.comparison-card').length,galleries:[...document.querySelectorAll('.comparison-card-head p')].map(node=>node.textContent),gallery:state.activeGallery,all:state.allGalleries})"));
  if (secondComparison.ids.join(',') !== 'smoke-base-a,compare-c' || !secondComparison.expanded || secondComparison.cards !== 2 || !secondComparison.galleries.includes('Comparison Archive') || secondComparison.gallery !== 'Smoke Archive' || !secondComparison.all) throw new Error(`Cross-collection comparison changed the library context or failed to expand (${JSON.stringify(secondComparison)}).`);
  await evaluate("for(const id of ['compare-d','compare-e']){document.querySelector(`[data-character-id=${id}]`).dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-context-action=compare]').click()}document.querySelector('[data-character-id=smoke-base-b]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-context-action=compare]').click()");
  const limitedComparison = JSON.parse(await evaluate("JSON.stringify({ids:state.comparisonIds,cards:document.querySelectorAll('.comparison-card').length,warning:document.querySelector('.toast')?.textContent})"));
  if (limitedComparison.ids.length !== 4 || limitedComparison.cards !== 4 || limitedComparison.ids.includes('smoke-base-b') || !limitedComparison.warning.includes('limited to four')) throw new Error(`Comparison did not enforce its four-record limit (${JSON.stringify(limitedComparison)}).`);
  await evaluate("document.querySelector('[data-compare-zoom=\"1\"]').click();document.querySelector('[data-compare-variant=compare-c][data-variant-index=\"1\"]').click()");
  const comparisonControls = JSON.parse(await evaluate("JSON.stringify({zoom:state.comparisonZoom,output:document.querySelector('.comparison-zoom output')?.textContent,layers:[...document.querySelectorAll('.comparison-zoom-layer')].map(layer=>getComputedStyle(layer).width),variant:state.comparisonVariants.get('compare-c'),selected:document.querySelectorAll('[data-compare-variant].active').length})"));
  if (comparisonControls.zoom !== 1.25 || comparisonControls.output !== '125%' || comparisonControls.layers.length !== 4 || comparisonControls.variant !== 1 || comparisonControls.selected !== 1) throw new Error(`Synchronized zoom or independent comparison variants failed (${JSON.stringify(comparisonControls)}).`);
  await evaluate("document.querySelector('[data-comparison-tab=dna]').click()");
  const comparisonDna = JSON.parse(await evaluate("JSON.stringify({tab:state.comparisonTab,lines:document.querySelectorAll('.comparison-card .dna-line').length,different:document.querySelectorAll('.comparison-card .dna-line.different').length})"));
  if (comparisonDna.tab !== 'dna' || comparisonDna.lines < 4 || comparisonDna.different < 3) throw new Error(`DNA comparison did not highlight differing lines (${JSON.stringify(comparisonDna)}).`);
  await evaluate("resetSelection('smoke-base-a');render('selection');document.querySelector('[data-remove-comparison=compare-e]').click()");
  const retainedQuickLook = JSON.parse(await evaluate("JSON.stringify({active:state.activeId,overlay:Boolean(document.querySelector('.quick-overlay')),records:state.comparisonIds.length})"));
  if (retainedQuickLook.active !== 'smoke-base-a' || !retainedQuickLook.overlay || retainedQuickLook.records !== 3) throw new Error(`Comparison removal disturbed the active Quick Look record (${JSON.stringify(retainedQuickLook)}).`);
  const comparisonKeyboard = JSON.parse(await evaluate("(()=>{const collapse=document.querySelector('[data-action=collapse-comparison]');collapse.focus();collapse.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));const afterEscape={expanded:state.comparisonExpanded,active:state.activeId,overlay:Boolean(document.querySelector('.quick-overlay'))};const expand=document.querySelector('[data-action=expand-comparison]');expand.focus();expand.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',bubbles:true,cancelable:true}));expand.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',bubbles:true,cancelable:true}));return JSON.stringify({afterEscape,afterShortcuts:{active:state.activeId,overlay:Boolean(document.querySelector('.quick-overlay')),modal:state.modal}})})()"));
  if (comparisonKeyboard.afterEscape.expanded || comparisonKeyboard.afterEscape.active !== 'smoke-base-a' || !comparisonKeyboard.afterEscape.overlay || comparisonKeyboard.afterShortcuts.active !== 'smoke-base-a' || !comparisonKeyboard.afterShortcuts.overlay || comparisonKeyboard.afterShortcuts.modal) throw new Error(`Comparison keyboard events leaked into the record behind the tray (${JSON.stringify(comparisonKeyboard)}).`);
  await evaluate("document.querySelector('.comparison-tray [data-action=clear-comparison]').click()");
  const clearedComparison = JSON.parse(await evaluate("JSON.stringify({ids:state.comparisonIds,tray:Boolean(document.querySelector('.comparison-tray')),active:state.activeId,overlay:Boolean(document.querySelector('.quick-overlay')),padded:document.querySelector('.main-content').classList.contains('has-comparison')})"));
  if (clearedComparison.ids.length || clearedComparison.tray || clearedComparison.active !== 'smoke-base-a' || !clearedComparison.overlay || clearedComparison.padded) throw new Error(`Clearing comparison did not preserve unrelated selection state (${JSON.stringify(clearedComparison)}).`);
  await evaluate("closeQuickLook();state.galleries=state.galleries.filter(gallery=>gallery.name!=='Comparison Archive');activateGallery('Smoke Archive');render()");
  await evaluate("state.galleryQuery='no matching collection';render()");
  if (!(await evaluate("Boolean(document.querySelector('.collection-empty')) && document.querySelectorAll('.collection-item').length===0"))) throw new Error('Collection search did not filter the navigation rail.');
  const densityAndGlowState = JSON.parse(await evaluate("(()=>{state.galleryQuery='';const character=getGallery().characters[0];const previous={title:character.title,glow:character.titleGlowColor};character.title='The Radiant';character.titleGlowColor='#ff00ff';state.view='cards';render();const comfortable=document.querySelector('.card-portrait').getBoundingClientRect().width;const titleStyle=getComputedStyle(document.querySelector('.card-info p'));const glow={overflow:titleStyle.overflow,whiteSpace:titleStyle.whiteSpace,shadow:titleStyle.textShadow};state.view='compact';render();const compact=document.querySelector('.card-portrait').getBoundingClientRect().width;character.title=previous.title;if(previous.glow)character.titleGlowColor=previous.glow;else delete character.titleGlowColor;render();return JSON.stringify({comfortable,compact,ratio:comfortable/compact,glow});})()"));
  if (densityAndGlowState.ratio < 1.35) throw new Error(`Comfortable grid portraits were not significantly larger than Compact grid portraits (${JSON.stringify(densityAndGlowState)}).`);
  if (densityAndGlowState.glow.overflow !== 'visible' || densityAndGlowState.glow.whiteSpace !== 'normal' || densityAndGlowState.glow.shadow === 'none') throw new Error(`Card titles still clipped their glow (${JSON.stringify(densityAndGlowState)}).`);
  if (!(await evaluate("Boolean(document.querySelector('.card-grid.compact')) && document.querySelector('[data-view=compact]').classList.contains('active')"))) throw new Error('Compact optical density was not available.');
  const livingContactState = JSON.parse(await evaluate("(()=>{localStorage.removeItem('ck3-living-contact');state.livingContact=false;state.view='cards';const character=getGallery().characters[0];character.images=['living.webm'];state.imageUrls.set(character.id,['living.webm']);render();const off={grid:document.querySelector('.card-grid').classList.contains('living'),pressed:document.querySelector('[data-action=toggle-living]').getAttribute('aria-pressed'),playback:document.querySelector('.character-card .portrait-video')?.dataset.portraitPlayback};document.querySelector('[data-action=toggle-living]').click();const on={grid:document.querySelector('.card-grid').classList.contains('living'),pressed:document.querySelector('[data-action=toggle-living]').getAttribute('aria-pressed'),playback:document.querySelector('.character-card .portrait-video')?.dataset.portraitPlayback,stored:localStorage.getItem('ck3-living-contact'),focused:document.activeElement?.dataset.action};document.querySelector('[data-action=toggle-living]').click();character.images=[];state.imageUrls.set(character.id,[]);render();return JSON.stringify({off,on,restored:localStorage.getItem('ck3-living-contact')})})()"));
  if (livingContactState.off.grid || livingContactState.off.pressed !== 'false' || livingContactState.off.playback !== 'viewport' || !livingContactState.on.grid || livingContactState.on.pressed !== 'true' || livingContactState.on.playback !== 'interaction' || livingContactState.on.stored !== 'true' || livingContactState.on.focused !== 'toggle-living' || livingContactState.restored !== 'false') throw new Error(`Living contact sheet did not preserve its optional playback and persistence contract (${JSON.stringify(livingContactState)}).`);
  await command('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 8, y: 8 });
  await delay(30);
  const livingAfterQuickLook = JSON.parse(await evaluate("(()=>{state.livingContact=true;const character=getGallery().characters[0];character.images=['living.webm'];state.imageUrls.set(character.id,['living.webm']);render();const card=document.querySelector('[data-character-id=smoke-base-a]');card.click();closeQuickLook();const video=card.querySelector('.portrait-video');return JSON.stringify({active:activePortraitVideos.has(video),hover:card.matches(':hover'),focusVisible:card.matches(':focus-visible'),focused:card.contains(document.activeElement),paused:video.paused});})()"));
  if (livingAfterQuickLook.active || livingAfterQuickLook.hover || !livingAfterQuickLook.focused) throw new Error(`Closing Quick Look incorrectly kept the unhovered Living portrait active (${JSON.stringify(livingAfterQuickLook)}).`);
  await evaluate("state.livingContact=false;const character=getGallery().characters[0];character.images=[];state.imageUrls.set(character.id,[]);render()");
  const boundedRenderState = JSON.parse(await evaluate("(async()=>{const gallery=getGallery();window.__opticalOriginalCharacters=gallery.characters;gallery.characters=Array.from({length:60},(_,index)=>({id:'optical-'+index,name:'Optical '+index,images:[],dna:'',tags:[],created:index,modified:index}));state.visibleLimit=48;state.view='cards';render();const initial=document.querySelectorAll('.character-card').length;const manualControl=Boolean(document.querySelector('[data-action=show-more]'));const sentinel=document.querySelector('[data-load-more]');sentinel?.scrollIntoView({block:'end',behavior:'instant'});for(let attempt=0;attempt<40&&document.querySelectorAll('.character-card').length<60;attempt+=1)await new Promise(resolve=>setTimeout(resolve,50));const expanded=document.querySelectorAll('.character-card').length;gallery.characters=window.__opticalOriginalCharacters;state.visibleLimit=48;render();return JSON.stringify({initial,expanded,manualControl,sentinel:Boolean(sentinel)})})()"));
  if (boundedRenderState.initial !== 48 || boundedRenderState.expanded !== 60 || boundedRenderState.manualControl || !boundedRenderState.sentinel) throw new Error(`Large libraries did not expand automatically while scrolling (${JSON.stringify(boundedRenderState)}).`);
  const pagingLayout = await evaluate(`(() => {
    const gallery = getGallery();
    gallery.characters = Array.from({ length: 150 }, (_, index) => ({
      id: 'paging-' + index, name: 'Paging ' + index, images: [], dna: '', created: index, modified: index,
      title: index % 2 ? 'A longer character title that can wrap across multiple lines in the grid' : '',
      tags: index % 3 ? ['norse', 'warrior'] : [],
    }));
    state.visibleLimit = 48;
    render();
    const main = document.querySelector('.main-content');
    main.scrollTo({ top: 0, behavior: 'instant' });
    const bounds = main.getBoundingClientRect();
    return { x: bounds.right - (bounds.width - main.clientWidth) / 2,
      top: bounds.top, bottom: bounds.bottom, initial: document.querySelectorAll('.character-card').length };
  })()`);
  const dragScrollbar = (type, y) => command('Input.dispatchMouseEvent', {
    type, x: pagingLayout.x, y, button: 'left',
    buttons: type === 'mouseReleased' ? 0 : 1, clickCount: type === 'mouseMoved' ? 0 : 1,
  });
  const scrollbarStart = pagingLayout.top + 12;
  await command('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pagingLayout.x, y: scrollbarStart });
  await delay(200);
  const pagingState = () => evaluate(`({ top: document.querySelector('.main-content').scrollTop,
    height: document.querySelector('.main-content').scrollHeight, cards: document.querySelectorAll('.character-card').length })`);
  const initialPagingState = await pagingState();
  const dragSteps = [];
  await dragScrollbar('mousePressed', scrollbarStart);
  for (const fraction of [0.25, 0.40, 0.55, 0.70, 0.85, 0.98]) {
    const y = scrollbarStart + (pagingLayout.bottom - scrollbarStart - 1) * fraction;
    await dragScrollbar('mouseMoved', y);
    await delay(120);
    dragSteps.push(await pagingState());
  }
  await dragScrollbar('mouseReleased', pagingLayout.bottom - 4);
  if (pagingLayout.initial !== 48 || dragSteps.at(-1).cards !== 150
    || dragSteps.some((step, index) => step.height !== initialPagingState.height || step.top < (dragSteps[index - 1]?.top || 0))) {
    throw new Error(`Scrollbar drag did not stay smooth through all portrait batches (${JSON.stringify({ initialPagingState, dragSteps })}).`);
  }
  for (const view of ['compact', 'table']) {
    const jump = await evaluate(`(async () => {
      state.view = ${JSON.stringify(view)};
      state.visibleLimit = 48;
      render();
      const main = document.querySelector('.main-content');
      const height = main.scrollHeight;
      main.scrollTo({ top: height, behavior: 'instant' });
      const top = main.scrollTop;
      for (let attempt = 0; attempt < 40 && state.visibleLimit < 150; attempt += 1) {
        await new Promise(resolve => setTimeout(resolve, 25));
      }
      return { height, top, afterHeight: main.scrollHeight, afterTop: main.scrollTop,
        count: main.querySelectorAll('[data-character-id]').length };
    })()`);
    if (jump.count !== 150 || jump.height !== jump.afterHeight || Math.abs(jump.top - jump.afterTop) > 1) {
      throw new Error(`Jumping to the bottom of the ${view} view changed the scroll range (${JSON.stringify(jump)}).`);
    }
  }
  /* Only 48 of these cards are real; the others are placeholders without an ID. They are
     invisible and inert, so a pointer above one reports the grid, as in a gap between cards.
     149 is a prime number, which leaves the last row short with any number of columns. */
  const lazyReorder = await evaluate(`(async () => {
    const gallery = getGallery();
    gallery.characters = gallery.characters.slice(0, 149);
    const previous = { sort: state.sort, sortMode: gallery.sortMode };
    const results = [];
    for (const place of ['second', 'gap', 'placeholder', 'end', 'start', 'redrawn']) {
      state.sort = 'recent';
      state.view = 'cards';
      state.visibleLimit = 48;
      render();
      const main = document.querySelector('.main-content');
      main.scrollTo({ top: 0, behavior: 'instant' });
      const before = visibleCharacters().map(character => character.id);
      const cards = [...document.querySelectorAll('.character-card')];
      const saves = window.__smokeSaveCount || 0;
      const dataTransfer = new DataTransfer();
      const grid = document.querySelector('.card-grid');
      const slots = [...grid.children].map(slot => slot.getBoundingClientRect());
      const left = slots.findIndex((slot, index) => slot.top > slots[0].bottom && slots[index + 1].top === slot.top);
      const lastColumn = Math.max(...slots.map(slot => slot.right));
      /* 'end' is the empty space beside the last card, close below a card of the row above. */
      const [dropTarget, clientX, clientY, index] = {
        second: [cards[1], slots[1].right - 2, slots[1].top + slots[1].height / 2, 1],
        gap: [grid, slots[left].right + 4, slots[left].top + 40, left],
        placeholder: [grid, slots[90].left + 20, slots[90].bottom - 5, 90],
        end: [grid, lastColumn - 20, slots.at(-1).top + 20, 148],
        start: [cards[0], slots[0].left + 20, slots[0].top + 20, 0],
        redrawn: [grid, slots[90].left + 20, slots[90].bottom - 5, 90],
      }[place];
      const at = { bubbles: true, cancelable: true, dataTransfer, clientX, clientY };
      cards[0].dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer }));
      dropTarget.dispatchEvent(new DragEvent('dragover', at));
      /* Another card slides under the resting pointer. An unanswered dragenter cancels the drop. */
      const welcome = !cards[3].dispatchEvent(new DragEvent('dragenter', at));
      /* The next batch loads before the pointer moves again. The move must stay on screen. */
      if (place === 'redrawn') { state.visibleLimit += 48; render(); }
      const kept = place !== 'redrawn' || (grid.children[index] === cards[0] && cards[0].classList.contains('dragging') && grid.classList.contains('is-reordering'));
      dropTarget.dispatchEvent(new DragEvent('drop', at));
      cards[0].dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer }));
      await new Promise(resolve => setTimeout(resolve, 60));
      const shown = [...document.querySelector('.card-grid').children];
      /* A file dragged over the list afterwards has nothing to do with the finished move. */
      const file = new DataTransfer();
      file.items.add(new File(['text'], 'note.txt'));
      const ignored = ['dragenter', 'dragover', 'drop'].map(type => shown[20].dispatchEvent(new DragEvent(type, { ...at, dataTransfer: file }))).every(Boolean);
      results.push({ place, index, welcome, kept, ignored, rendered: shown.filter(slot => slot.matches('.character-card')).length, sameCard: shown[index] === cards[0], before, visible: visibleCharacters().map(character => character.id),
        stored: gallery.characters.map(character => character.id), sort: state.sort, saves: (window.__smokeSaveCount || 0) - saves });
    }
    /* A redraw can take the dragged card off the page. The drag still has to end with it. */
    const removed = document.querySelector('.character-card');
    removed.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() }));
    removed.remove();
    removed.dispatchEvent(new DragEvent('dragend', { bubbles: true }));
    const ended = reorderSession === null;
    state.sort = previous.sort;
    if (previous.sortMode === undefined) delete gallery.sortMode; else gallery.sortMode = previous.sortMode;
    return { ended, results };
  })()`);
  if (!lazyReorder.ended) throw new Error('A drag did not end because its card had left the page.');
  for (const { place, index, welcome, kept, ignored, rendered, sameCard, before, visible, stored, sort, saves } of lazyReorder.results) {
    if (!welcome) throw new Error(`The browser would cancel a drop while the other cards are still moving (${place}).`);
    if (!kept) throw new Error('A redraw during a drag put the card back while the user still held it.');
    const [moved, ...others] = before;
    const expected = [...others.slice(0, index), moved, ...others.slice(index)];
    if (!sameCard || rendered !== (place === 'redrawn' ? 96 : Math.max(48, index + 1))) throw new Error(`A dropped card is not drawn where it was dropped (${JSON.stringify({ place, index, rendered, sameCard })}).`);
    if (!ignored) throw new Error(`A file dragged over the list after a move was treated as that move (${place}).`);
    if (before.length !== 149 || JSON.stringify(visible) !== JSON.stringify(expected)) {
      throw new Error(`Dragging a card in a partly loaded collection did not put it where it was dropped (${JSON.stringify({ place, index, landed: visible.indexOf(moved), rendered, before: before.slice(0, 5), visible: visible.slice(0, 5) })}).`);
    }
    const saved = place === 'start' ? sort === 'recent' && saves === 0 : sort === 'custom' && saves === 1 && JSON.stringify(stored) === JSON.stringify(expected);
    if (!saved) throw new Error(`A dropped card was not saved exactly once, or a drop in place was saved (${JSON.stringify({ place, sort, saves })}).`);
  }
  /* Real mouse input, because only the browser knows what lies under the pointer: the dock and
     the comparison bar cover part of the empty space below the cards. The last row is full. */
  let dragData = null;
  const onDrag = ({ data }) => { const { method, params } = JSON.parse(data); if (method === 'Input.dragIntercepted') dragData = params.data; };
  socket.addEventListener('message', onDrag);
  await command('Input.setInterceptDrags', { enabled: true });
  for (const [target, accepted] of [['[data-action="filters"]', false], ['#search-input', false], ['.comparison-chip', false], ['.archive-footer', true], ['.main-content', true]]) {
    const plan = await evaluate(`(async () => {
      const gallery = getGallery();
      const columns = getComputedStyle(document.querySelector('.card-grid')).gridTemplateColumns.split(' ').length;
      gallery.characters = Array.from({ length: columns * 2 }, (_, index) => ({ id: 'drop-' + index, name: 'Drop ' + index, images: [], dna: '', tags: [], created: index + 1, modified: index + 1 }));
      state.sort = 'recent';
      state.comparisonIds = ${JSON.stringify(target)} === '.comparison-chip' ? ['drop-0', 'drop-1'] : [];
      state.comparisonExpanded = false;
      render();
      const main = document.querySelector('.main-content');
      main.scrollTo({ top: main.scrollHeight, behavior: 'instant' });
      await new Promise(resolve => setTimeout(resolve, 350));
      const middle = (element) => { const rect = element.getBoundingClientRect(); return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }; };
      const to = ${JSON.stringify(target)} === '.main-content'
        ? { x: main.getBoundingClientRect().left + 8, y: middle(document.querySelector('.command-dock')).y }
        : middle(document.querySelector(${JSON.stringify(target)}));
      return { from: middle([...document.querySelectorAll('.character-card')][columns]), to, moved: columns, hit: Boolean(document.elementFromPoint(to.x, to.y)?.closest(${JSON.stringify(target)})),
        before: visibleCharacters().map(character => character.id), saves: window.__smokeSaveCount || 0 };
    })()`);
    const { from, to } = plan;
    const mouse = (type, point, buttons) => command('Input.dispatchMouseEvent', { type, ...point, button: 'left', buttons, clickCount: 1 });
    const drag = (type, point) => command('Input.dispatchDragEvent', { type, ...point, data: dragData });
    dragData = null;
    await mouse('mousePressed', from, 1);
    for (let step = 1; step <= 10 && !dragData; step += 1) { await mouse('mouseMoved', { x: from.x + step * 4, y: from.y }, 1); await delay(20); }
    if (!dragData || !plan.hit) throw new Error(`The drag to ${target} could not be tested (${JSON.stringify({ started: Boolean(dragData), ...plan })}).`);
    await drag('dragEnter', from);
    for (let step = 1; step <= 6; step += 1) await drag('dragOver', { x: from.x + (to.x - from.x) * step / 6, y: from.y + (to.y - from.y) * step / 6 });
    await drag('drop', to);
    await mouse('mouseReleased', to, 0);
    await delay(60);
    const dropped = await evaluate("({visible:visibleCharacters().map(character=>character.id),sort:state.sort,saves:window.__smokeSaveCount||0,dragging:Boolean(reorderSession)})");
    const expected = plan.before.filter((_id, index) => !accepted || index !== plan.moved).concat(accepted ? plan.before[plan.moved] : []);
    if (JSON.stringify(dropped.visible) !== JSON.stringify(expected) || dropped.saves - plan.saves !== Number(accepted) || dropped.sort !== (accepted ? 'custom' : 'recent') || dropped.dragging) {
      throw new Error(`A card dropped on ${target} was ${accepted ? 'not moved to the end' : 'moved, although nothing there takes cards'} (${JSON.stringify({ expected, ...dropped })}).`);
    }
  }
  await command('Input.setInterceptDrags', { enabled: false });
  socket.removeEventListener('message', onDrag);
  await evaluate("state.comparisonIds=[];state.sort='recent';delete getGallery().sortMode;getGallery().characters=window.__opticalOriginalCharacters;state.visibleLimit=48;state.view='cards';render()");
  const restrainedArchiveChrome = JSON.parse(await evaluate("(()=>{const status=document.querySelector('.card-status');return JSON.stringify({subtitle:document.querySelector('.heading-subtitle')?.textContent.trim(),forbiddenCopy:document.querySelector('.main-content').textContent.includes('A living collection of faces & DNA')||document.querySelector('.main-content').textContent.includes('A visual sample library'),statusText:status?.textContent.trim(),statusLabel:status?.getAttribute('aria-label'),statusTitle:status?.title,topbarBorder:getComputedStyle(document.querySelector('.topbar')).borderBottomWidth})})()"));
  if (!/^\d+ characters$/.test(restrainedArchiveChrome.subtitle) || restrainedArchiveChrome.forbiddenCopy || restrainedArchiveChrome.statusText || !restrainedArchiveChrome.statusLabel || restrainedArchiveChrome.statusTitle !== restrainedArchiveChrome.statusLabel || restrainedArchiveChrome.topbarBorder !== '0px') throw new Error(`Restrained archive labels or seamless sticky header regressed (${JSON.stringify(restrainedArchiveChrome)}).`);
  /* An animation is soon over, so look for it in the request that starts it. */
  const collectionMotionState = JSON.parse(await evaluate("(()=>{state.galleries.push({name:'Second Archive',characters:[{id:'all-view-second',name:'Zulu record',title:'Second title',images:['all-view.png'],dna:'second dna',tags:['second'],created:3,modified:3}]});document.querySelector('[data-filter=all]').click();const shared=document.querySelector('[data-character-id=smoke-base-a]');const entering=document.querySelector('[data-character-id=all-view-second]');const animations=entering.getAnimations();return JSON.stringify({shared:shared.getAnimations().length,entering:animations.length,delay:animations[0]?.effect?.getTiming().delay,indicator:document.querySelector('.collection-active-indicator')?.dataset.visible})})()"));
  const allGalleryState = JSON.parse(await evaluate("JSON.stringify({active:state.allGalleries,heading:document.querySelector('.archive-heading h1')?.textContent,count:document.querySelectorAll('.character-card').length,draggable:document.querySelectorAll('.character-card[draggable=true]').length,selectDisabled:document.querySelector('[data-action=batch-select]')?.disabled,customVisible:sortControlMarkup().includes('Custom'),firstCount:state.galleries[0].characters.length})"));
  if (!allGalleryState.active || allGalleryState.heading !== 'All characters' || allGalleryState.count !== 3 || allGalleryState.draggable || !allGalleryState.selectDisabled || allGalleryState.customVisible) throw new Error(`All characters did not expose a bounded, mutation-safe global view (${JSON.stringify(allGalleryState)}).`);
  if (collectionMotionState.shared < 1 || collectionMotionState.entering < 1 || collectionMotionState.delay < 0 || collectionMotionState.indicator !== 'false') throw new Error(`Collection changes did not preserve shared cards and stage new rows (${JSON.stringify(collectionMotionState)}).`);
  await evaluate("state.sort='name';render();document.querySelector('[data-character-id=smoke-base-b]').click();document.querySelector('[data-action=next-character]').click()");
  if ((await evaluate("state.activeId")) !== 'all-view-second' || (await evaluate("state.activeGallery")) !== 'Second Archive') throw new Error('Quick Look did not bind the owning collection while crossing collection boundaries.');
  await evaluate("document.querySelector('#character-title').value='Owned title';document.querySelector('#character-title').dispatchEvent(new Event('change',{bubbles:true}))");
  await delay(30);
  const ownerEditState = JSON.parse(await evaluate("JSON.stringify({firstTitles:state.galleries[0].characters.map(character=>character.title),secondTitle:state.galleries[1].characters[0].title,portraitTarget:activePortraitTarget(),metadata:document.querySelector('.quick-metadata')?.textContent})"));
  if (ownerEditState.firstTitles.includes('Owned title') || ownerEditState.secondTitle !== 'Owned title' || ownerEditState.portraitTarget.galleryName !== 'Second Archive' || !ownerEditState.metadata.includes('Second Archive')) throw new Error(`Global editing did not stay bound to the owning collection (${JSON.stringify(ownerEditState)}).`);
  await evaluate("state.focusContext='variant';state.selectedVariantIndex=0;deleteSelectedVariant()");
  await delay(30);
  if (await evaluate("state.galleries[0].characters.some(character=>character.images.includes('all-view.png')) || state.galleries[1].characters[0].images.length")) throw new Error('Variant deletion affected the wrong collection or did not update the owner.');
  await evaluate("showDeleteConfirmation();document.querySelector('[data-action=confirm-delete]').click()");
  await delay(30);
  const ownerDeleteState = JSON.parse(await evaluate("JSON.stringify({first:state.galleries[0].characters.map(character=>character.id),second:state.galleries[1].characters.map(character=>character.id)})"));
  if (ownerDeleteState.first.join(',') !== 'smoke-base-a,smoke-base-b' || ownerDeleteState.second.length) throw new Error(`Global deletion affected the wrong collection (${JSON.stringify(ownerDeleteState)}).`);
  await evaluate("state.galleries=state.galleries.filter(gallery=>gallery.name!=='Second Archive');activateGallery('Smoke Archive');render()");
  const collectionIndicatorState = JSON.parse(await evaluate("(()=>{const indicator=document.querySelector('.collection-active-indicator');return JSON.stringify({visible:indicator.dataset.visible,opacity:indicator.style.opacity,transform:indicator.style.transform})})()"));
  if (collectionIndicatorState.visible !== 'true' || collectionIndicatorState.opacity !== '1' || !collectionIndicatorState.transform.includes('translateY')) throw new Error(`The measured collection indicator did not follow the active collection (${JSON.stringify(collectionIndicatorState)}).`);
  await evaluate("window.__retainedSmokeCard=document.querySelector('[data-character-id=smoke-base-b]');document.querySelector('[data-character-id=smoke-base-a]').click()");
  if (!(await evaluate("window.__retainedSmokeCard===document.querySelector('[data-character-id=smoke-base-b]')"))) throw new Error('Selecting a character replaced an unrelated character card instead of reconciling it by ID.');
  const firstName = await evaluate("document.querySelector('.character-card h3').textContent");
  await evaluate("document.querySelector('.character-card').click()");
  if ((await evaluate("document.querySelector('.inspector-title h2')?.textContent")) !== firstName) throw new Error('Inspector did not open the selected character.');
  await until("!document.querySelector('.quick-sheet')?.getAnimations().length");
  const quickLookState = JSON.parse(await evaluate("JSON.stringify({overlay:Boolean(document.querySelector('.quick-overlay')),role:document.querySelector('.quick-sheet')?.getAttribute('role'),modal:document.querySelector('.quick-sheet')?.getAttribute('aria-modal'),label:document.querySelector('.quick-sheet')?.getAttribute('aria-labelledby'),tabs:document.querySelectorAll('[data-quick-tab]').length,previous:Boolean(document.querySelector('[data-action=previous-character]')),next:Boolean(document.querySelector('[data-action=next-character]')),flight:Boolean(document.querySelector('.portrait-flight'))})"));
  if (!quickLookState.overlay || quickLookState.role !== 'dialog' || quickLookState.modal !== 'true' || !quickLookState.label || quickLookState.tabs !== 3 || !quickLookState.previous || !quickLookState.next || quickLookState.flight) throw new Error(`Quick Look did not expose its dialog contract without a card flight (${JSON.stringify(quickLookState)}).`);
  const quickPresentation = JSON.parse(await evaluate("(()=>{const card=document.querySelector(`[data-character-id=\"${state.activeId}\"] .card-portrait`).getBoundingClientRect();const quick=document.querySelector('.quick-sheet .inspector-portrait').getBoundingClientRect();const size=selector=>parseFloat(getComputedStyle(document.querySelector(selector)).fontSize);return JSON.stringify({cardRatio:card.width/card.height,quickRatio:quick.width/quick.height,cardHeight:card.height,quickHeight:quick.height,body:size('body'),cardTitle:size('.card-info h3'),quickTitle:size('#character-title'),quickTag:size('.quick-sheet .inspector-tags .tag'),quickTab:size('.quick-tabs button'),quickMetadata:size('.quick-metadata dd')});})()"));
  if (Math.abs(quickPresentation.cardRatio - quickPresentation.quickRatio) > .01) throw new Error(`Quick Look portrait framing did not match the card aspect ratio (${JSON.stringify(quickPresentation)}).`);
  if (quickPresentation.body < 14 || quickPresentation.cardTitle < 12 || quickPresentation.quickTitle < 14 || quickPresentation.quickTag < 12 || quickPresentation.quickTab < 13 || quickPresentation.quickMetadata < 13) throw new Error(`Readable type scale was not applied to the library and Quick Look (${JSON.stringify(quickPresentation)}).`);
  const oddDate = await evaluate("(()=>{const character=getActiveCharacter();const {created}=character;character.created='one day';try{render();return document.querySelector('.quick-metadata')?.textContent;}catch(error){return error.message;}finally{character.created=created;render();}})()");
  if (!/Created\s*Not recorded/.test(oddDate)) throw new Error(`A record with an unreadable date did not open (${oddDate}).`);
  const oddImageLink = await evaluate("(()=>{const character=getActiveCharacter();const count=()=>document.querySelectorAll('.character-card').length;const before=count();character.imageUrl={odd:true};try{render();return count()===before?'':'cards are missing';}catch(error){return error.message;}finally{delete character.imageUrl;render();}})()");
  if (oddImageLink) throw new Error(`One record with an odd image link broke the gallery (${oddImageLink}).`);
  const nameType = JSON.parse(await evaluate("(()=>{const measure=()=>{const heading=document.querySelector('.quick-sheet .quick-name-heading');const title=document.querySelector('#character-title');return {headingHeight:heading.getBoundingClientRect().height,titleTop:title.getBoundingClientRect().top,fontSize:parseFloat(getComputedStyle(heading).fontSize)}};const before=measure();document.querySelector('[data-action=edit-character-name]').click();const input=document.querySelector('#character-name-input');const style=getComputedStyle(input);const during=measure();const editor=parseFloat(style.fontSize);const box={border:style.borderTopWidth,outline:style.outlineStyle,background:style.backgroundColor,shadow:style.boxShadow};const selection={start:input.selectionStart,end:input.selectionEnd,length:input.value.length};input.dataset.cancelled='true';input.blur();return JSON.stringify({before,during,editor,box,selection})})()"));
  if (nameType.before.fontSize !== nameType.editor) throw new Error(`Quick Look name editor changed the heading size on click (${JSON.stringify(nameType)}).`);
  if (nameType.box.border !== '0px' || nameType.box.outline !== 'none' || nameType.box.shadow !== 'none' || nameType.box.background !== 'rgba(0, 0, 0, 0)') throw new Error(`Quick Look name editor looked like a text box (${JSON.stringify(nameType)}).`);
  if (Math.abs(nameType.before.headingHeight - nameType.during.headingHeight) > .5 || Math.abs(nameType.before.titleTop - nameType.during.titleTop) > .5) throw new Error(`Quick Look name editor shifted the panel layout (${JSON.stringify(nameType)}).`);
  if (nameType.selection.start !== nameType.selection.length || nameType.selection.end !== nameType.selection.length) throw new Error(`Quick Look name editor selected the whole name (${JSON.stringify(nameType.selection)}).`);
  await delay(30);
  await evaluate("document.querySelector('[data-action=edit-character-name]').click()");
  await evaluate("(()=>{const input=document.querySelector('#character-name-input');input.value='Renamed Inline';input.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}))})()");
  await delay(30);
  if (!(await evaluate("getActiveCharacter().name === 'Renamed Inline' && document.querySelector('.quick-name-button span')?.textContent === 'Renamed Inline'"))) throw new Error('Inline Quick Look rename did not save and display the new name.');
  await evaluate("(()=>{getActiveCharacter().name="+JSON.stringify(firstName)+";render()})()");
  const editingShortcuts = JSON.parse(await evaluate("(()=>{document.querySelector('[data-action=edit-character-name]').click();const input=document.querySelector('#character-name-input');const count=()=>state.galleries.reduce((total,gallery)=>total+gallery.characters.length,0);const before=count();input.dispatchEvent(new KeyboardEvent('keydown',{key:'d',ctrlKey:true,bubbles:true,cancelable:true}));const afterDuplicate=count();input.dispatchEvent(new KeyboardEvent('keydown',{key:'F2',bubbles:true,cancelable:true}));return JSON.stringify({before,afterDuplicate,afterManage:count(),focused:document.activeElement===input,connected:input.isConnected,modal:Boolean(state.modal),editing:state.characterNameRenameSource===getActiveCharacter()?.id});})()"));
  if (editingShortcuts.before !== editingShortcuts.afterDuplicate || editingShortcuts.before !== editingShortcuts.afterManage || !editingShortcuts.focused || !editingShortcuts.connected || editingShortcuts.modal || !editingShortcuts.editing) throw new Error(`Ctrl+D or F2 interrupted inline character renaming (${JSON.stringify(editingShortcuts)}).`);
  await evaluate("(()=>{const input=document.querySelector('#character-name-input');input.dataset.cancelled='true';input.blur();})()");
  await delay(30);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'F2',bubbles:true,cancelable:true}))");
  const manageFocus = JSON.parse(await evaluate("(()=>{const input=document.querySelector('#manage-name');return JSON.stringify({open:Boolean(input),focused:document.activeElement===input,start:input?.selectionStart,end:input?.selectionEnd,length:input?.value.length});})()"));
  if (!manageFocus.open || !manageFocus.focused || manageFocus.start !== 0 || manageFocus.end !== manageFocus.length) throw new Error(`Manage did not focus and select its name editor (${JSON.stringify(manageFocus)}).`);
  await evaluate("document.querySelector('[data-action=close-modal]').click()");
  const quickFocusTrap = JSON.parse(await evaluate("(()=>{const sheet=document.querySelector('.quick-sheet');const controls=[...sheet.querySelectorAll('button:not(:disabled),input:not(:disabled)')];const first=controls[0];const last=controls.at(-1);last.focus();last.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab',bubbles:true,cancelable:true}));return JSON.stringify({first:document.activeElement===first,inside:sheet.contains(document.activeElement)})})()"));
  if (!quickFocusTrap.first || !quickFocusTrap.inside) throw new Error(`Quick Look did not contain keyboard focus (${JSON.stringify(quickFocusTrap)}).`);
  const quickOrder = JSON.parse(await evaluate("JSON.stringify(visibleCharacters().map(character=>character.id))"));
  const turnPage = async (action) => JSON.parse(await evaluate(`(()=>{document.querySelector('[data-action=${action}]').click();return JSON.stringify({active:state.activeId,direction:document.querySelector('.portrait-flight')?.dataset.direction})})()`));
  const nextPage = await turnPage('next-character');
  if (nextPage.active !== quickOrder[1]) throw new Error('Quick Look next navigation did not move to the next visible record.');
  if (nextPage.direction !== '1') throw new Error('Quick Look next navigation did not use a directional portrait transition.');
  const previousPage = await turnPage('previous-character');
  if (previousPage.active !== quickOrder[0]) throw new Error('Quick Look previous navigation did not restore the previous visible record.');
  if (previousPage.direction !== '-1') throw new Error('Quick Look previous navigation did not reverse the portrait transition.');
  await evaluate("document.querySelector('[data-action=next-character]').click();document.querySelector('[data-quick-tab=dna]').click()");
  if (!(await evaluate("document.querySelector('.quick-dna')?.textContent.includes('base dna') && Boolean(document.querySelector('.quick-sheet [data-action=copy-dna]')) && document.querySelector('.quick-sheet .portrait-upload-trigger')?.getAttribute('aria-label') === 'Add portrait variant'"))) throw new Error('Quick Look DNA view did not show real record DNA, its copy action, and the portrait upload trigger.');
  await evaluate("document.querySelector('[data-quick-tab=notes]').click()");
  if (!(await evaluate("Boolean(document.querySelector('.quick-sheet .field-note'))"))) throw new Error('Quick Look Notes view did not preserve the notes workflow.');
  await evaluate("document.querySelector('[data-quick-tab=overview]').click();document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  const closedQuickLook = JSON.parse(await evaluate("JSON.stringify({active:state.activeId,overlay:Boolean(document.querySelector('.quick-overlay')),focus:document.activeElement?.dataset.characterId})"));
  if (closedQuickLook.active || closedQuickLook.overlay || closedQuickLook.focus !== quickOrder[0]) throw new Error(`Quick Look Escape did not close and restore library focus (${JSON.stringify(closedQuickLook)}).`);
  const portraitLanded = () => until("!document.querySelector('.portrait-flight')");
  await portraitLanded();
  if (await evaluate("Boolean(document.querySelector('.portrait-flight'))")) throw new Error('Quick Look portrait flights were not cleaned up after settling.');
  const quickPagination = JSON.parse(await evaluate(`(()=>{const gallery=getGallery();const originals=gallery.characters;const previousSort=state.sort;const previousLimit=state.visibleLimit;gallery.characters=[...originals,...Array.from({length:50},(_,index)=>({id:'quick-page-'+index,name:'Quick page '+index,title:'',images:[],dna:'',tags:[],created:index,modified:index}))];state.sort='custom';state.visibleLimit=2;state.activeId=null;quickLookReturnId=null;render();const second=visibleCharacters()[1].id;const third=visibleCharacters()[2].id;document.querySelector('[data-character-id="'+second+'"]').click();document.querySelector('[data-action=next-character]').click();const during={active:state.activeId,third,limit:state.visibleLimit,cards:document.querySelectorAll('.character-card').length,activeCard:Boolean(document.querySelector('[data-character-id="'+third+'"]')),overlay:Boolean(document.querySelector('.quick-overlay'))};closeQuickLook();const closed={focus:document.activeElement?.dataset.characterId,second,returnFlight:Boolean(document.querySelector('.portrait-flight'))};gallery.characters=originals;state.sort=previousSort;state.visibleLimit=previousLimit;render();return JSON.stringify({during,closed})})()`));
  if (quickPagination.during.active !== quickPagination.during.third || quickPagination.during.limit < 3 || quickPagination.during.cards < 3 || !quickPagination.during.activeCard || !quickPagination.during.overlay) throw new Error(`Quick Look navigation did not grow the rendered record window (${JSON.stringify(quickPagination)}).`);
  if (quickPagination.closed.focus !== quickPagination.closed.second || !quickPagination.closed.returnFlight) throw new Error(`Growing Quick Look navigation lost its return focus or portrait flight (${JSON.stringify(quickPagination)}).`);
  await portraitLanded();
  await command('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
  await evaluate("document.querySelector('[data-character-id=smoke-base-a]').click()");
  if (await evaluate("Boolean(document.querySelector('.portrait-flight'))")) throw new Error('Reduced motion did not bypass the Quick Look opening flight.');
  await evaluate('closeQuickLook()');
  if (await evaluate("Boolean(document.querySelector('.portrait-flight'))")) throw new Error('Reduced motion did not bypass the Quick Look return flight.');
  await command('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
  await evaluate("document.querySelector('[data-character-id=smoke-base-a]').click()");
  const fixtureId = 'smoke-variant-fixture';
  await evaluate(`(()=>{const gallery=getGallery();gallery.characters=gallery.characters.filter(character=>character.id!==${JSON.stringify(fixtureId)});gallery.characters.push({id:${JSON.stringify(fixtureId)},name:'Smoke Variant Fixture',title:'',images:['fixture-1.png','fixture-2.png','fixture-3.png'],dna:'fixture dna',tags:['smoke'],created:1,modified:Date.now()+10000});state.imageUrls.set(${JSON.stringify(fixtureId)},['data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%221%22 height=%221%22%3E%3Crect width=%221%22 height=%221%22 fill=%22red%22/%3E%3C/svg%3E','data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%221%22 height=%221%22%3E%3Crect width=%221%22 height=%221%22 fill=%22green%22/%3E%3C/svg%3E','data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%221%22 height=%221%22%3E%3Crect width=%221%22 height=%221%22 fill=%22blue%22/%3E%3C/svg%3E']);state.favorites.delete(${JSON.stringify(fixtureId)});localStorage.setItem('ck3-favorites',JSON.stringify([...state.favorites]));state.query='';clearFilters(false);state.filterPanelOpen=false;state.sort='recent';gallery.sortMode='recent';render();return true;})()`);
  const pinnedCropTarget = await evaluate(`(()=>{const targetId='smoke-base-a';state.activeId=targetId;openClipboardSource({dataUrl:'data:image/png;base64,iVBORw0KGgo=',width:1,height:1},{characterId:targetId,galleryName:'Smoke Archive'});state.activeId='smoke-base-b';const cropTarget=state.cropSession?.characterId;state.modal=null;state.cropSession=null;render('modal');return cropTarget})()`);
  if (pinnedCropTarget !== 'smoke-base-a') throw new Error('An asynchronous portrait source did not retain its initiating character.');
  if (!(await evaluate("(async()=>{for(const type of ['image/gif','image/png']){if(!await openClipboardFile({type,name:'too-large.image',size:MAX_ANIMATED_PORTRAIT_BYTES+1}).then(()=>false,error=>/50 MB/.test(error.message)))return false}return true})()"))) throw new Error('Oversized clipboard images were read before their size limit was enforced.');
  const initialDragOrder = JSON.parse(await evaluate("JSON.stringify([...document.querySelectorAll('.character-card')].map(card=>card.dataset.characterId))"));
  if (initialDragOrder.length < 2) throw new Error('Custom ordering requires at least two fixture cards.');
  /* The page marks the card in the next frame. Without a graphics card that frame can come later
     than any short wait, so look in the frame itself. */
  const physicalDragState = JSON.parse(await evaluate(`(()=>{const cards=[...document.querySelectorAll('.character-card')];const source=cards[0];const target=cards[1];const rect=target.getBoundingClientRect();const transfer=new DataTransfer();window.__smokeDragTransfer=transfer;window.__smokeDragSource=source;window.__smokeDragTarget=target;source.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:transfer}));target.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:transfer,clientX:rect.right-2,clientY:rect.top+rect.height/2}));const siblingAnimations=target.getAnimations().length;return new Promise(resolve=>requestAnimationFrame(()=>resolve(JSON.stringify({dragging:source.classList.contains('dragging'),reordering:document.querySelector('.card-grid').classList.contains('is-reordering'),siblingAnimations,slit:getComputedStyle(source,'::before').content,lift:getComputedStyle(source.querySelector('.card-portrait')).transform}))));})()`));
  if (!physicalDragState.dragging || !physicalDragState.reordering || physicalDragState.siblingAnimations < 1 || physicalDragState.slit === 'none' || physicalDragState.lift === 'none') throw new Error(`Physical reordering did not lift the portrait, show the insertion slit, and FLIP siblings (${JSON.stringify(physicalDragState)}).`);
  const settlingAnimations = await evaluate(`(()=>{const source=window.__smokeDragSource;const target=window.__smokeDragTarget;const rect=target.getBoundingClientRect();const transfer=window.__smokeDragTransfer;target.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:transfer,clientX:rect.right-2,clientY:rect.top+rect.height/2}));source.dispatchEvent(new DragEvent('dragend',{bubbles:true,dataTransfer:transfer}));return source.getAnimations().length;})()`);
  if (settlingAnimations < 1) throw new Error('A dropped portrait did not animate back to a settled state.');
  await delay(100);
  const expectedDragOrder = [initialDragOrder[1], initialDragOrder[0], ...initialDragOrder.slice(2)];
  const savedDragState = JSON.parse(await evaluate("JSON.stringify({visible:[...document.querySelectorAll('.character-card')].map(card=>card.dataset.characterId),stored:getGallery().characters.map(character=>character.id),sort:state.sort,gallerySort:getGallery().sortMode,select:document.querySelector('[data-action=sort-menu]').dataset.sortValue,saves:window.__smokeSaveCount||0})"));
  if (JSON.stringify(savedDragState.visible) !== JSON.stringify(expectedDragOrder)) throw new Error('Drag-and-drop did not reposition the character card.');
  if (JSON.stringify(savedDragState.stored) !== JSON.stringify(expectedDragOrder)) throw new Error('Custom card order was not stored in the gallery.');
  if (savedDragState.sort !== 'custom' || savedDragState.gallerySort !== 'custom' || savedDragState.select !== 'custom') throw new Error('Dragging did not switch the collection to Custom sorting.');
  if (savedDragState.saves < 1) throw new Error('Custom card order did not trigger a save.');
  const cancelledDragState = JSON.parse(await evaluate(`(()=>{const cards=[...document.querySelectorAll('.character-card')];const before=cards.map(card=>card.dataset.characterId);const source=cards[0];const target=cards[1];const rect=target.getBoundingClientRect();const transfer=new DataTransfer();source.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:transfer}));target.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:transfer,clientX:rect.right-2,clientY:rect.top+rect.height/2}));source.dispatchEvent(new DragEvent('dragend',{bubbles:true,dataTransfer:transfer}));return JSON.stringify({before,after:[...document.querySelectorAll('.character-card')].map(card=>card.dataset.characterId),animations:document.querySelector('[data-character-id="'+before[0]+'"]').getAnimations().length,reordering:Boolean(document.querySelector('.is-reordering'))})})()`));
  if (JSON.stringify(cancelledDragState.before) !== JSON.stringify(cancelledDragState.after) || cancelledDragState.animations < 1 || cancelledDragState.reordering) throw new Error(`Cancelled reordering did not restore and settle the original order (${JSON.stringify(cancelledDragState)}).`);
  if (await evaluate("Boolean(document.querySelector('.sort-control select'))")) throw new Error('Sort control retained the unthemeable native select.');
  await evaluate("document.querySelector('[data-action=sort-menu]').click()");
  await delay(30);
  const sortMenuState = JSON.parse(await evaluate("(()=>{const trigger=document.querySelector('[data-action=sort-menu]');const menu=document.querySelector('.sort-menu');const selected=menu?.querySelector('[aria-selected=true]');const menuStyle=getComputedStyle(menu);const triggerStyle=getComputedStyle(trigger);return JSON.stringify({open:trigger.classList.contains('active'),expanded:trigger.getAttribute('aria-expanded'),options:menu?.querySelectorAll('[data-sort]').length||0,selected:selected?.dataset.sort,focused:document.activeElement?.dataset.sort,activeTag:document.activeElement?.tagName,activeText:document.activeElement?.textContent,background:menuStyle.backgroundColor,color:menuStyle.color,animation:menuStyle.animationName,transition:triggerStyle.transitionDuration,caret:getComputedStyle(trigger.querySelector('.icon')).transform});})()"));
  if (!sortMenuState.open || sortMenuState.expanded !== 'true' || sortMenuState.options !== 4 || sortMenuState.selected !== 'custom' || sortMenuState.focused !== 'custom') throw new Error(`Themed sort menu did not open and focus the current sort (${JSON.stringify(sortMenuState)}).`);
  if (sortMenuState.background === 'rgb(255, 255, 255)' || sortMenuState.animation === 'none' || sortMenuState.transition === '0s' || sortMenuState.caret === 'none') throw new Error('Sort menu lacked themed colors or animated trigger and popup states.');
  await evaluate("document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowDown',bubbles:true}))");
  if ((await evaluate("document.activeElement?.dataset.sort")) !== 'name') throw new Error('Sort menu arrow navigation did not move to the next option.');
  await evaluate("document.activeElement.click()");
  await delay(30);
  const nameSortState = JSON.parse(await evaluate("JSON.stringify({sort:state.sort,open:Boolean(document.querySelector('.sort-menu')),label:document.querySelector('[data-action=sort-menu] strong')?.textContent,names:[...document.querySelectorAll('.character-card h3')].map(item=>item.textContent)})"));
  if (nameSortState.sort !== 'name' || nameSortState.open || nameSortState.label !== 'Name A-Z' || nameSortState.names.join('|') !== [...nameSortState.names].sort((a,b)=>a.localeCompare(b)).join('|')) throw new Error('Selecting a themed sort option did not apply and close the menu.');
  await evaluate("document.querySelector('[data-action=sort-menu]').click();document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  const escapeSortState = JSON.parse(await evaluate("JSON.stringify({menu:Boolean(document.querySelector('.sort-menu')),modal:state.modal,activeMenu:state.activeMenu,filter:state.filterPanelOpen,sort:state.sortMenuOpen,crop:Boolean(state.cropSession),capture:Boolean(state.captureSession)})"));
  if (escapeSortState.menu) throw new Error(`Escape did not close the sort menu (${JSON.stringify(escapeSortState)}).`);
  await evaluate("setSortMode('recent')");
  await evaluate("state.view='table';state.activeId=null;render()");
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .table-avatar').dispatchEvent(new MouseEvent('mouseenter'))`);
  const portraitPreview = JSON.parse(await evaluate(`(()=>{const row=document.querySelector('[data-character-id="${fixtureId}"]');const thumbnail=row.querySelector('.table-avatar > img');const preview=row.querySelector('.table-portrait-preview');const image=preview?.querySelector('img');const rect=preview?.getBoundingClientRect();return JSON.stringify({visible:preview?.classList.contains('visible'),width:rect?.width||0,height:rect?.height||0,left:rect?.left||0,right:rect?.right||0,viewport:innerWidth,sameImage:thumbnail?.src===image?.src,selected:state.activeId});})()`));
  if (!portraitPreview.visible || portraitPreview.width < 180 || portraitPreview.height < 200 || !portraitPreview.sameImage) throw new Error(`List portrait hover preview was missing or too small (${portraitPreview.width}x${portraitPreview.height}).`);
  if (portraitPreview.left < 0 || portraitPreview.right > portraitPreview.viewport || portraitPreview.selected !== null) throw new Error('List portrait hover preview escaped the viewport or selected its row.');
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .table-avatar').dispatchEvent(new MouseEvent('mouseleave'))`);
  if (await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .table-portrait-preview').classList.contains('visible')`)) throw new Error('List portrait preview did not close after hover ended.');
  await evaluate("state.view='cards';render()");
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"]').click()`);
  await delay(100);
  if ((await evaluate("normalizedCharacter({name:'Legacy',title:'Uncatalogued character'}).title")) !== '') throw new Error('Legacy placeholder title was not normalized to empty.');
  if (await evaluate(`Boolean(document.querySelector('[data-character-id="${fixtureId}"] .card-info p'))`)) throw new Error('Untitled character card rendered a subtitle placeholder.');
  if ((await evaluate("document.querySelector('#character-title')?.value")) !== '') throw new Error('Untitled character did not show an empty title editor.');
  await evaluate("const titleInput=document.querySelector('#character-title');titleInput.value='Duchess of Rome';titleInput.dispatchEvent(new Event('change',{bubbles:true}))");
  await delay(30);
  if ((await evaluate("getActiveCharacter().title")) !== 'Duchess of Rome') throw new Error('Character title editor did not persist its value.');
  await evaluate("render()");
  if ((await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .card-info p')?.textContent`)) !== 'Duchess of Rome') throw new Error('Saved character title did not appear on the card.');
  const titlePresentation = JSON.parse(await evaluate(`(()=>{const card=document.querySelector('[data-character-id="${fixtureId}"] .card-info p');const inspector=document.querySelector('#character-title');return JSON.stringify({cardColor:getComputedStyle(card).color,inspectorColor:getComputedStyle(inspector).color,cardGlow:getComputedStyle(card).textShadow,inspectorGlow:getComputedStyle(inspector).textShadow});})()`));
  if (titlePresentation.cardColor !== titlePresentation.inspectorColor || titlePresentation.cardGlow !== titlePresentation.inspectorGlow) throw new Error(`Character title presentation differed between the card and inspector (${JSON.stringify(titlePresentation)}).`);
  if (await evaluate("Boolean(normalizedCharacter({name:'Unsafe',nameColor:'red;display:none',titleColor:'#12345g',titleGlowColor:'#12345g'}).nameColor)")) throw new Error('Invalid character appearance colors were not removed during normalization.');
  await evaluate("getGallery().characters.push({id:'smoke-unsafe-appearance',name:'Unsafe Appearance',title:'Still visible',nameColor:'#000000',titleColor:'red;display:none',titleGlowColor:'red;display:none',images:[],dna:'',tags:[],created:0,modified:0});render()");
  const unsafeAppearance = JSON.parse(await evaluate("(()=>{const record=document.querySelector('[data-character-id=smoke-unsafe-appearance]');return JSON.stringify({display:getComputedStyle(record).display,name:record.style.getPropertyValue('--character-name-color'),title:record.style.getPropertyValue('--character-title-color'),glow:record.style.getPropertyValue('--character-title-glow-color'),body:getComputedStyle(document.body).display});})()"));
  if (unsafeAppearance.display === 'none' || unsafeAppearance.body === 'none' || unsafeAppearance.name !== '#000000' || unsafeAppearance.title || unsafeAppearance.glow) throw new Error(`Custom or unsafe stored appearance was handled incorrectly at the CSS sink (${JSON.stringify(unsafeAppearance)}).`);
  await evaluate("getGallery().characters=getGallery().characters.filter(character=>character.id!=='smoke-unsafe-appearance');render()");
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))`);
  if (!(await evaluate("Boolean(document.querySelector('[data-context-action=customize-appearance]'))"))) throw new Error('Character context menu did not offer appearance customization.');
  await evaluate("document.querySelector('[data-context-action=customize-appearance]').click()");
  const appearanceDialogState = JSON.parse(await evaluate("JSON.stringify({dialog:Boolean(document.querySelector('.appearance-modal')),role:document.querySelector('.appearance-modal')?.getAttribute('role'),modal:document.querySelector('.appearance-modal')?.getAttribute('aria-modal'),label:document.querySelector('.appearance-modal')?.getAttribute('aria-labelledby'),nameSwatches:document.querySelectorAll('[data-appearance-field=nameColor] [data-appearance-color]').length,titleSwatches:document.querySelectorAll('[data-appearance-field=titleColor] [data-appearance-color]').length,glowSwatches:document.querySelectorAll('[data-appearance-field=titleGlowColor] [data-appearance-color]').length,namePicker:document.querySelector('#appearance-name-color')?.type,titlePicker:document.querySelector('#appearance-title-color')?.type,glowPicker:document.querySelector('#appearance-title-glow-color')?.type,previewName:document.querySelector('.appearance-preview strong')?.textContent,previewTitle:document.querySelector('.appearance-preview span')?.textContent})"));
  if (!appearanceDialogState.dialog || appearanceDialogState.role !== 'dialog' || appearanceDialogState.modal !== 'true' || !appearanceDialogState.label || appearanceDialogState.nameSwatches < 6 || appearanceDialogState.titleSwatches < 6 || appearanceDialogState.glowSwatches < 6 || appearanceDialogState.namePicker !== 'color' || appearanceDialogState.titlePicker !== 'color' || appearanceDialogState.glowPicker !== 'color' || appearanceDialogState.previewName !== 'Smoke Variant Fixture' || appearanceDialogState.previewTitle !== 'Duchess of Rome') throw new Error(`Appearance dialog did not expose a complete accessible editor (${JSON.stringify(appearanceDialogState)}).`);
  await evaluate("(()=>{const controls=[...document.querySelectorAll('.appearance-modal button:not(:disabled),.appearance-modal input:not(:disabled)')];controls.at(-1).focus();controls.at(-1).dispatchEvent(new KeyboardEvent('keydown',{key:'Tab',bubbles:true,cancelable:true}));})()");
  if (!(await evaluate("document.activeElement===document.querySelector('.appearance-modal button:not(:disabled)')"))) throw new Error('Appearance dialog did not contain keyboard focus.');
  await evaluate("document.querySelector('[data-appearance-field=nameColor] [data-appearance-color=\"#df966d\"]').click()");
  await delay(30);
  if ((await evaluate("getComputedStyle(document.querySelector('.appearance-preview strong')).color")) !== 'rgb(223, 150, 109)') throw new Error('Name-color swatch did not update the live appearance preview.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  if (await evaluate("'nameColor' in getActiveCharacter() || 'titleColor' in getActiveCharacter() || 'titleGlowColor' in getActiveCharacter()")) throw new Error('Canceling appearance customization changed the character record.');
  await evaluate("showCharacterAppearanceModal();(()=>{const name=document.querySelector('#appearance-name-color');name.value='#ff0000';name.dispatchEvent(new Event('input',{bubbles:true}));const title=document.querySelector('#appearance-title-color');title.value='#00ff00';title.dispatchEvent(new Event('input',{bubbles:true}));const glow=document.querySelector('#appearance-title-glow-color');glow.value='#ff0000';glow.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('[data-action=save-appearance]').click();})()");
  await delay(30);
  const unrestrictedAppearance = JSON.parse(await evaluate(`(()=>{const character=getActiveCharacter();const card=document.querySelector('[data-character-id="${fixtureId}"]');return JSON.stringify({name:character.nameColor,title:character.titleColor,glow:character.titleGlowColor,renderedName:getComputedStyle(card.querySelector('h3')).color,renderedTitle:getComputedStyle(card.querySelector('.card-info p')).color,renderedGlow:getComputedStyle(card.querySelector('.card-info p')).textShadow,modal:Boolean(document.querySelector('.appearance-modal'))});})()`));
  if (unrestrictedAppearance.name !== '#ff0000' || unrestrictedAppearance.title !== '#00ff00' || unrestrictedAppearance.glow !== '#ff0000' || unrestrictedAppearance.renderedName !== 'rgb(255, 0, 0)' || unrestrictedAppearance.renderedTitle !== 'rgb(0, 255, 0)' || unrestrictedAppearance.renderedGlow === 'none' || unrestrictedAppearance.modal) throw new Error(`Custom title appearance was not saved without theme restrictions (${JSON.stringify(unrestrictedAppearance)}).`);
  await evaluate("getActiveCharacter().nameColor='#d6b76b';getActiveCharacter().titleColor='#c8cec5';getActiveCharacter().titleGlowColor='#8fb8c9';getActiveCharacter().modified=4242;render();showCharacterAppearanceModal()");
  await evaluate("(()=>{const name=document.querySelector('#appearance-name-color');name.value='#7ac7b4';name.dispatchEvent(new Event('input',{bubbles:true}));const title=document.querySelector('#appearance-title-color');title.value='#d99aa5';title.dispatchEvent(new Event('input',{bubbles:true}));const glow=document.querySelector('#appearance-title-glow-color');glow.value='#d795ff';glow.dispatchEvent(new Event('input',{bubbles:true}));})()");
  const preservedAppearanceDraft = JSON.parse(await evaluate("(()=>{window.__appearanceNameInput=document.querySelector('#appearance-name-color');render();return JSON.stringify({same:window.__appearanceNameInput===document.querySelector('#appearance-name-color'),name:document.querySelector('[data-appearance-field=nameColor]').dataset.appearanceValue,title:document.querySelector('[data-appearance-field=titleColor]').dataset.appearanceValue,glow:document.querySelector('[data-appearance-field=titleGlowColor]').dataset.appearanceValue});})()"));
  if (!preservedAppearanceDraft.same || preservedAppearanceDraft.name !== '#7ac7b4' || preservedAppearanceDraft.title !== '#d99aa5' || preservedAppearanceDraft.glow !== '#d795ff') throw new Error(`Full render discarded the appearance draft (${JSON.stringify(preservedAppearanceDraft)}).`);
  await delay(30);
  const customAppearancePreview = JSON.parse(await evaluate("(()=>{const preview=document.querySelector('.appearance-preview');const title=preview.querySelector('span');return JSON.stringify({name:getComputedStyle(preview.querySelector('strong')).color,title:getComputedStyle(title).color,shadow:getComputedStyle(title).textShadow,nameSelected:preview.style.getPropertyValue('--character-name-color'),titleSelected:preview.style.getPropertyValue('--character-title-color'),glowSelected:preview.style.getPropertyValue('--character-title-glow-color')});})()"));
  if (customAppearancePreview.name !== 'rgb(122, 199, 180)' || customAppearancePreview.title !== 'rgb(217, 154, 165)' || customAppearancePreview.shadow === 'none' || customAppearancePreview.nameSelected !== '#7ac7b4' || customAppearancePreview.titleSelected !== '#d99aa5' || customAppearancePreview.glowSelected !== '#d795ff') throw new Error(`Custom appearance colors did not update the preview (${JSON.stringify(customAppearancePreview)}).`);
  await evaluate("window.__appearanceSaveLibrary=saveLibrary;saveLibrary=async()=>false;document.querySelector('[data-action=save-appearance]').click()");
  await delay(30);
  const failedAppearanceSave = JSON.parse(await evaluate("JSON.stringify({name:getActiveCharacter().nameColor,title:getActiveCharacter().titleColor,glow:getActiveCharacter().titleGlowColor,modified:getActiveCharacter().modified})"));
  if (failedAppearanceSave.name !== '#d6b76b' || failedAppearanceSave.title !== '#c8cec5' || failedAppearanceSave.glow !== '#8fb8c9' || failedAppearanceSave.modified !== 4242) throw new Error(`Failed appearance persistence did not restore the previous character style (${JSON.stringify(failedAppearanceSave)}).`);
  await evaluate("saveLibrary=window.__appearanceSaveLibrary;showCharacterAppearanceModal();(()=>{const name=document.querySelector('#appearance-name-color');name.value='#7ac7b4';name.dispatchEvent(new Event('input',{bubbles:true}));const title=document.querySelector('#appearance-title-color');title.value='#d99aa5';title.dispatchEvent(new Event('input',{bubbles:true}));const glow=document.querySelector('#appearance-title-glow-color');glow.value='#d795ff';glow.dispatchEvent(new Event('input',{bubbles:true}));})();document.querySelector('[data-action=save-appearance]').click()");
  await delay(30);
  const savedAppearance = JSON.parse(await evaluate(`(()=>{const character=getActiveCharacter();const card=document.querySelector('[data-character-id="${fixtureId}"]');return JSON.stringify({nameColor:character.nameColor,titleColor:character.titleColor,titleGlowColor:character.titleGlowColor,cardName:getComputedStyle(card.querySelector('h3')).color,cardTitle:getComputedStyle(card.querySelector('.card-info p')).color,cardGlow:getComputedStyle(card.querySelector('.card-info p')).textShadow,inspectorName:getComputedStyle(document.querySelector('.inspector-title h2')).color,inspectorTitle:getComputedStyle(document.querySelector('#character-title')).color,inspectorGlow:getComputedStyle(document.querySelector('#character-title')).textShadow});})()`));
  if (savedAppearance.nameColor !== '#7ac7b4' || savedAppearance.titleColor !== '#d99aa5' || savedAppearance.titleGlowColor !== '#d795ff' || savedAppearance.cardName !== 'rgb(122, 199, 180)' || savedAppearance.cardTitle !== 'rgb(217, 154, 165)' || savedAppearance.cardGlow === 'none' || savedAppearance.inspectorName !== 'rgb(122, 199, 180)' || savedAppearance.inspectorTitle !== 'rgb(217, 154, 165)' || savedAppearance.inspectorGlow === 'none') throw new Error(`Saved appearance did not reach card and inspector views (${JSON.stringify(savedAppearance)}).`);
  await evaluate("state.view='table';render()");
  const tableAppearance = JSON.parse(await evaluate(`(()=>{const row=document.querySelector('[data-character-id="${fixtureId}"]');return JSON.stringify({name:getComputedStyle(row.querySelector('.table-name strong')).color,title:getComputedStyle(row.querySelector('.table-name small')).color,glow:getComputedStyle(row.querySelector('.table-name small')).textShadow});})()`));
  if (tableAppearance.name !== 'rgb(122, 199, 180)' || tableAppearance.title !== 'rgb(217, 154, 165)' || tableAppearance.glow === 'none') throw new Error(`Saved appearance did not reach compact-list view (${JSON.stringify(tableAppearance)}).`);
  await evaluate("state.view='cards';render();showCharacterAppearanceModal();document.querySelector('[data-action=reset-appearance]').click();document.querySelector('[data-action=save-appearance]').click()");
  await delay(30);
  const resetAppearance = JSON.parse(await evaluate(`(()=>{const character=getActiveCharacter();const card=document.querySelector('[data-character-id="${fixtureId}"]');return JSON.stringify({hasName:'nameColor' in character,hasTitle:'titleColor' in character,hasGlow:'titleGlowColor' in character,name:getComputedStyle(card.querySelector('h3')).color,title:getComputedStyle(card.querySelector('.card-info p')).color,glow:getComputedStyle(card.querySelector('.card-info p')).textShadow});})()`));
  if (resetAppearance.hasName || resetAppearance.hasTitle || resetAppearance.hasGlow || resetAppearance.name !== 'rgb(28, 29, 36)' || resetAppearance.title !== 'rgb(139, 140, 151)' || resetAppearance.glow !== 'none') throw new Error(`Reset appearance did not restore the default card style (${JSON.stringify(resetAppearance)}).`);
  const cardFooterText = await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .card-bottom')?.textContent||''`);
  if (/portraits?/i.test(cardFooterText)) throw new Error('Character card still displayed the redundant portrait count.');
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] [data-action="favorite"]').click()`);
  await delay(30);
  const favoriteState = JSON.parse(await evaluate(`(()=>{const button=document.querySelector('[data-character-id="${fixtureId}"] [data-action="favorite"]');return JSON.stringify({active:button.classList.contains('active'),fill:getComputedStyle(button.querySelector('.icon')).fill});})()`));
  if (!favoriteState.active || favoriteState.fill === 'none') throw new Error(`Favorite star was not filled when active (${favoriteState.fill}).`);
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] [data-action="favorite"]').click()`);
  const variantCount = await evaluate("document.querySelectorAll('.variant-thumb').length");
  if (variantCount !== 3) throw new Error('Renderer variant fixture was not created.');
  if ((await evaluate("new Set([...document.querySelectorAll('.variant-thumb img')].map(image=>image.src)).size")) !== variantCount) throw new Error('Portrait variants did not render their distinct images.');
  const originalCover = await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .card-portrait>img').src`);
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] [data-cycle-portrait="1"]').click()`);
  await delay(30);
  const cycledCover = await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .card-portrait>img').src`);
  if (cycledCover === originalCover) throw new Error('Character card cover arrow did not cycle the portrait.');
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] [data-cycle-portrait="-1"]').click()`);
  await delay(30);
  if ((await evaluate(`document.querySelector('[data-character-id="${fixtureId}"] .card-portrait>img').src`)) !== originalCover) throw new Error('Previous cover arrow did not restore the original portrait.');
  const selectedVariant = 2;
  await evaluate(`document.querySelector('[data-variant="${selectedVariant}"]').click()`);
  await delay(100);
  if (!(await evaluate(`document.querySelector('[data-variant="${selectedVariant}"]').classList.contains('selected')`))) throw new Error('Portrait variant did not become selected.');
  const focusedVariant = await evaluate("document.activeElement?.dataset.variant");
  if (focusedVariant !== String(selectedVariant)) {
    const focusState = await evaluate("JSON.stringify({context:state.focusContext,index:state.selectedVariantIndex,activeTag:document.activeElement?.tagName,activeClass:document.activeElement?.className})");
    throw new Error(`Portrait variant did not retain keyboard focus (focused ${focusedVariant}; ${focusState}).`);
  }
  if (!(await evaluate(`document.querySelector('.inspector-portrait img').src===document.querySelector('[data-variant="${selectedVariant}"] img').src`))) throw new Error('Selected portrait variant did not update the large preview.');
  const smokePortraitVideoPath = path.join(smokeDataDirectory, 'portrait-playback.webm');
  fs.writeFileSync(smokePortraitVideoPath, Buffer.from(webCodecsCapture.payload, 'base64'));
  const smokePortraitVideoUrl = pathToFileURL(smokePortraitVideoPath).toString();
  await foregroundPage();
  const webmPortrait = JSON.parse(await evaluate(`(async()=>{const character=getGallery().characters.find(item=>item.id===${JSON.stringify(fixtureId)});character.images[0]='capture.webm';state.imageUrls.set(${JSON.stringify(fixtureId)},[${JSON.stringify(smokePortraitVideoUrl)},...state.imageUrls.get(${JSON.stringify(fixtureId)}).slice(1)]);state.selectedVariantIndex=0;state.focusContext='variant';render();await new Promise(resolve=>setTimeout(resolve,500));const card=document.querySelector('[data-character-id="${fixtureId}"] .card-portrait video');const inspector=document.querySelector('.inspector-portrait video');const thumbnail=document.querySelector('[data-variant="0"] video');const primary={card:Boolean(card),inspector:Boolean(inspector),thumbnail:Boolean(thumbnail),loop:card?.loop,muted:card?.muted,autoplay:card?.autoplay,playsInline:card?.playsInline,preload:card?.preload,controls:card?.controls,cardPaused:card?.paused,inspectorPaused:inspector?.paused,thumbnailPaused:thumbnail?.paused,thumbnailReadyState:thumbnail?.readyState};thumbnail.closest('.variant-thumb').focus();render('selection');await new Promise(resolve=>setTimeout(resolve,100));const focusedThumbnailPlaying=document.querySelector('[data-variant="0"] video')?.paused===false;state.view='table';render();const row=document.querySelector('[data-character-id="${fixtureId}"]');row.scrollIntoView({block:'center'});await new Promise(resolve=>setTimeout(resolve,250));const mini=row.querySelector('.table-avatar > video');const preview=row.querySelector('.table-portrait-preview video');const hiddenPreviewPaused=preview?.paused;row.querySelector('.table-avatar').dispatchEvent(new MouseEvent('mouseenter'));await new Promise(resolve=>setTimeout(resolve,150));const hoveredPreviewPlaying=preview?.paused===false;row.querySelector('.table-avatar').dispatchEvent(new MouseEvent('mouseleave'));await new Promise(resolve=>setTimeout(resolve,50));const closedPreviewPaused=preview?.paused;state.view='cards';state.selectedVariantIndex=${selectedVariant};render();await new Promise(resolve=>setTimeout(resolve,100));state.modal='<div class="modal-backdrop"><div class="modal"></div></div>';render('modal');await new Promise(resolve=>setTimeout(resolve,50));const modalPaused=[...document.querySelectorAll('.portrait-video')].every(video=>video.paused);state.modal=null;render('modal');return JSON.stringify({...primary,focusedThumbnailPlaying,miniPaused:mini?.paused,hiddenPreviewPaused,hoveredPreviewPlaying,closedPreviewPaused,modalPaused});})()`));
  if (!webmPortrait.card || !webmPortrait.inspector || !webmPortrait.thumbnail || !webmPortrait.loop || !webmPortrait.muted || webmPortrait.autoplay || !webmPortrait.playsInline || webmPortrait.preload !== 'metadata' || webmPortrait.controls) throw new Error(`WebM portraits did not retain the controlled muted-looping media contract (${JSON.stringify(webmPortrait)}).`);
  if (webmPortrait.cardPaused || webmPortrait.inspectorPaused || webmPortrait.thumbnailPaused !== true || webmPortrait.thumbnailReadyState < 2) throw new Error(`Visible and first-frame WebM playback policy was incorrect (${JSON.stringify(webmPortrait)}).`);
  if (!webmPortrait.focusedThumbnailPlaying) throw new Error(`Focused WebM variant playback was lost after inspector morphing (${JSON.stringify(webmPortrait)}).`);
  if (webmPortrait.hiddenPreviewPaused !== true || !webmPortrait.hoveredPreviewPlaying || webmPortrait.closedPreviewPaused !== true) throw new Error(`Compact-list WebM playback policy was incorrect (${JSON.stringify(webmPortrait)}).`);
  if (!webmPortrait.modalPaused) throw new Error(`Archive WebM playback continued behind a modal (${JSON.stringify(webmPortrait)}).`);
  const compactWebmPlayback = JSON.parse(await evaluate(`(async()=>{state.view='table';render();const row=document.querySelector('[data-character-id="${fixtureId}"]');row.style.cssText='position:fixed;top:96px;left:360px;z-index:10';await new Promise(resolve=>setTimeout(resolve,250));const mini=row.querySelector('.table-avatar > video');const preview=row.querySelector('.table-portrait-preview video');const visibleMiniPaused=mini?.paused;row.style.top='-10000px';await new Promise(resolve=>setTimeout(resolve,250));return JSON.stringify({visibleMiniPaused,offscreenMiniPaused:mini?.paused,previewPaused:preview?.paused});})()`));
  if (compactWebmPlayback.visibleMiniPaused || compactWebmPlayback.offscreenMiniPaused !== true || compactWebmPlayback.previewPaused !== true) throw new Error(`Compact-list WebM playback policy was incorrect (${JSON.stringify(compactWebmPlayback)}).`);
  const morphedWebmPreview = JSON.parse(await evaluate(`(async()=>{state.view='table';render();const avatar=document.querySelector('[data-character-id="${fixtureId}"] .table-avatar');avatar.dispatchEvent(new MouseEvent('mouseenter'));await new Promise(resolve=>setTimeout(resolve,100));const played=avatar.querySelector('.table-portrait-preview video')?.paused===false;render();await new Promise(resolve=>setTimeout(resolve,100));const preview=document.querySelector('[data-character-id="${fixtureId}"] .table-portrait-preview');return JSON.stringify({played,visible:preview?.classList.contains('visible'),paused:preview?.querySelector('video')?.paused});})()`));
  if (!morphedWebmPreview.played || morphedWebmPreview.visible || morphedWebmPreview.paused !== true) throw new Error(`Morphed list preview retained stale WebM playback (${JSON.stringify(morphedWebmPreview)}).`);
  const detachedWebmPreview = JSON.parse(await evaluate(`(async()=>{state.view='table';render();const avatar=document.querySelector('[data-character-id="${fixtureId}"] .table-avatar');avatar.dispatchEvent(new MouseEvent('mouseenter'));await new Promise(resolve=>setTimeout(resolve,100));const preview=avatar.querySelector('.table-portrait-preview video');const played=preview.paused===false;let pauses=0;const pause=preview.pause.bind(preview);preview.pause=()=>{pauses+=1;return pause()};state.view='cards';render();return JSON.stringify({played,detached:!preview.isConnected,pauses});})()`));
  if (!detachedWebmPreview.played || !detachedWebmPreview.detached || detachedWebmPreview.pauses < 1) throw new Error(`Detached WebM preview was not paused during morph cleanup (${JSON.stringify(detachedWebmPreview)}).`);
  const focusedWebmPortrait = JSON.parse(await evaluate(`(async()=>{state.view='cards';state.selectedVariantIndex=0;state.focusContext='variant';render();const card=document.querySelector('[data-character-id="${fixtureId}"]');card.scrollIntoView({block:'center',behavior:'instant'});await new Promise(resolve=>setTimeout(resolve,200));const video=card.querySelector('.portrait-video');video.pause();portraitVisibility.set(video,false);window.dispatchEvent(new Event('focus'));await new Promise(resolve=>setTimeout(resolve,200));const resumed=video.paused===false&&portraitVisibility.get(video)===true;const decoded=video.readyState>=2&&video.videoWidth>0&&video.videoHeight>0;let range=0;if(decoded){const canvas=document.createElement('canvas');canvas.width=video.videoWidth;canvas.height=video.videoHeight;const context=canvas.getContext('2d',{willReadFrequently:true});context.drawImage(video,0,0);const pixels=context.getImageData(0,0,canvas.width,canvas.height).data;let minimum=255;let maximum=0;for(let offset=0;offset<pixels.length;offset+=64){minimum=Math.min(minimum,pixels[offset],pixels[offset+1],pixels[offset+2]);maximum=Math.max(maximum,pixels[offset],pixels[offset+1],pixels[offset+2])}range=maximum-minimum}return JSON.stringify({resumed,decoded,range,readyState:video.readyState})})()`));
  if (!focusedWebmPortrait.resumed || !focusedWebmPortrait.decoded || focusedWebmPortrait.range <= 4) throw new Error(`Window focus did not restore a visible, decoded WebM portrait (${JSON.stringify(focusedWebmPortrait)}).`);
  await evaluate("state.view='cards';render()");
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',bubbles:true}))");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete-variant]'))"))) throw new Error('Delete did not target the selected portrait variant.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"]').click()`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',bubbles:true}))");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete]'))"))) throw new Error('Re-selecting the character card did not restore character deletion focus.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  await evaluate("document.querySelector('.inspector-footer [data-action=open-dna]').click()");
  await delay(50);
  const workbenchLayout = JSON.parse(await evaluate("(()=>{const modal=document.querySelector('.dna-modal').getBoundingClientRect();const input=document.querySelector('#dna-input').getBoundingClientRect();const tops=[...document.querySelectorAll('.dna-actions button')].map(button=>button.getBoundingClientRect().top);return JSON.stringify({width:modal.width,inputHeight:input.height,tops});})()"));
  if (workbenchLayout.width < 1000 || workbenchLayout.inputHeight < 420) throw new Error(`DNA workbench remained too small (${workbenchLayout.width}x${workbenchLayout.inputHeight}).`);
  if (workbenchLayout.tops.length !== 3 || Math.max(...workbenchLayout.tops) - Math.min(...workbenchLayout.tops) > 2) throw new Error('DNA actions were not aligned in one row.');
  const dnaBeforeHomogenize = `genes={ hair_color={ 76 255 251 255 }\ngene_name = { "val1" 10 "val2" 20 }\n${Array.from({ length: 80 }, (_, index) => `comment_${index}`).join('\n')}`;
  await evaluate(`const dnaInput=document.querySelector('#dna-input');dnaInput.value=${JSON.stringify(dnaBeforeHomogenize)};dnaInput.dispatchEvent(new Event('input',{bubbles:true}));dnaInput.scrollTop=120`);
  await evaluate("document.querySelector('[data-action=homogenize-dna]').click()");
  const homogenizedDna = await evaluate("document.querySelector('#dna-input').value");
  if (!homogenizedDna.includes('genes={ hair_color={ 76 255 76 255 }') || !homogenizedDna.includes('gene_name = { "val1" 10 "val1" 10 }')) throw new Error('DNA homogenize did not handle both nested and line-leading genes.');
  if (Math.abs((await evaluate("document.querySelector('#dna-input').scrollTop")) - 120) > 1) throw new Error('Homogenize DNA changed the editor scroll position.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'z',ctrlKey:true,bubbles:true}))");
  if ((await evaluate("document.querySelector('#dna-input').value")) !== dnaBeforeHomogenize) throw new Error('Ctrl+Z did not undo DNA homogenization.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'y',ctrlKey:true,bubbles:true}))");
  if ((await evaluate("document.querySelector('#dna-input').value")) !== homogenizedDna) throw new Error('Ctrl+Y did not redo DNA homogenization.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'z',ctrlKey:true,bubbles:true}))");
  await evaluate("document.querySelector('[data-action=clear-dna]').click()");
  if ((await evaluate("document.querySelector('#dna-input').value")) !== '' || !(await evaluate("document.querySelector('#dna-count').textContent.includes('0 characters')"))) throw new Error('Clear DNA did not empty the editor and update its count.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'z',ctrlKey:true,bubbles:true}))");
  if ((await evaluate("document.querySelector('#dna-input').value")) !== dnaBeforeHomogenize) throw new Error('Ctrl+Z did not undo Clear DNA.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'y',ctrlKey:true,bubbles:true}))");
  if ((await evaluate("document.querySelector('#dna-input').value")) !== '') throw new Error('Ctrl+Y did not redo Clear DNA.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'z',ctrlKey:true,bubbles:true}))");
  await evaluate("document.querySelector('[data-action=clear-dna]').click()");
  if ((await evaluate("getActiveCharacter().dna")) !== 'fixture dna') throw new Error('DNA tools saved before Save DNA was used.');
  await evaluate("document.querySelector('.dna-modal [data-action=close-modal]').click()");
  const clipboardDna = 'ruler_designer_1={\n\ttype=male\n\tgenes={\n\t\thair_color={ 4 229 178 229 }\n\t\tgene_chin_width={ "chin_width_neg" 144 "chin_width_neg" 143 }\n\t}\n}';
  if (!(await evaluate(`isValidCk3Dna(${JSON.stringify(clipboardDna)})`))) throw new Error('Plain-text CK3 DNA was not recognized.');
  if (!(await evaluate("isValidCk3Dna(btoa('\\0'.repeat(80)))"))) throw new Error('Base64 CK3 DNA payload was not recognized.');
  if (await evaluate("isValidCk3Dna('ordinary copied text')")) throw new Error('Arbitrary clipboard text was accepted as CK3 DNA.');
  await evaluate(`openClipboardDna(${JSON.stringify(clipboardDna)},false)`);
  await delay(30);
  const clipboardDnaState = JSON.parse(await evaluate("JSON.stringify({value:document.querySelector('#dna-input')?.value,focus:document.activeElement?.dataset.action,inEditor:document.activeElement?.id==='dna-input'})"));
  if (clipboardDnaState.value !== clipboardDna || clipboardDnaState.focus !== 'save-dna' || clipboardDnaState.inEditor) throw new Error(`Clipboard DNA workbench was not prefilled with Save DNA focused (${JSON.stringify(clipboardDnaState)}).`);
  const preservedDnaState = JSON.parse(await evaluate(`(()=>{const input=document.querySelector('#dna-input');window.__preservedDnaInput=input;input.value=${JSON.stringify(`${clipboardDna}\n# unsaved`)};input.setSelectionRange(7,7);render();const result={same:window.__preservedDnaInput===document.querySelector('#dna-input'),value:document.querySelector('#dna-input').value,start:document.querySelector('#dna-input').selectionStart};document.querySelector('#dna-input').value=${JSON.stringify(clipboardDna)};return JSON.stringify(result);})()`));
  if (!preservedDnaState.same || preservedDnaState.value !== `${clipboardDna}\n# unsaved` || preservedDnaState.start !== 7) throw new Error(`Unrelated render replaced or reset the live DNA editor (${JSON.stringify(preservedDnaState)}).`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))");
  await delay(30);
  if (await evaluate("Boolean(document.querySelector('.dna-modal'))")) throw new Error('Enter did not close the clipboard DNA workbench after saving.');
  if ((await evaluate("getActiveCharacter().dna")) !== clipboardDna) throw new Error('Enter did not save clipboard DNA to the selected character.');
  await evaluate("navigator.clipboard.writeText=async(value)=>{window.__copiedDna=value}");
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'c',ctrlKey:true,bubbles:true}))");
  await delay(30);
  if ((await evaluate("window.__copiedDna")) !== clipboardDna || !(await evaluate("document.querySelector('.toast')?.textContent.includes('DNA copied to clipboard.')"))) throw new Error('Ctrl+C did not copy the selected character DNA with confirmation.');
  const quickLookToast = JSON.parse(await evaluate("(()=>{const toast=document.querySelector('.toast');const sheet=document.querySelector('.quick-sheet');if(!toast||!sheet)return JSON.stringify({quick:Boolean(sheet),toast:Boolean(toast)});const rect=toast.getBoundingClientRect();const panel=sheet.getBoundingClientRect();const style=getComputedStyle(toast);return JSON.stringify({quick:true,toast:true,z:Number(style.zIndex),quickZ:Number(getComputedStyle(sheet.closest('.quick-overlay')).zIndex),pointerEvents:style.pointerEvents,overlapsPanel:rect.left<panel.right&&rect.right>panel.left&&rect.top<panel.bottom&&rect.bottom>panel.top,insideViewport:rect.left>=0&&rect.top>=0&&rect.right<=innerWidth&&rect.bottom<=innerHeight})})()"));
  if (!quickLookToast.quick || !quickLookToast.toast || !quickLookToast.overlapsPanel || !quickLookToast.insideViewport || quickLookToast.z <= quickLookToast.quickZ || quickLookToast.pointerEvents !== 'none') throw new Error(`Quick Look obscured its non-blocking DNA copy confirmation (${JSON.stringify(quickLookToast)}).`);
  const replacementDna = clipboardDna.replace('4 229 178 229', '5 228 177 228');
  await evaluate(`document.querySelector('[data-character-id="${fixtureId}"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))`);
  if (!(await evaluate("document.querySelector('.context-menu')?.textContent.includes('Copy DNA') && document.querySelector('.context-menu')?.textContent.includes('Paste DNA')"))) throw new Error('Character context menu did not expose DNA copy and paste actions.');
  await evaluate(`pasteDnaFromClipboard(${JSON.stringify(replacementDna)})`);
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-paste-dna]'))"))) throw new Error('Pasting DNA over an existing value did not request confirmation.');
  if ((await evaluate("getActiveCharacter().dna")) !== clipboardDna) throw new Error('Clipboard DNA overwrote the record before confirmation.');
  await evaluate("document.querySelector('[data-action=confirm-paste-dna]').click()");
  await delay(30);
  if ((await evaluate("document.querySelector('#dna-input')?.value")) !== replacementDna || (await evaluate("document.activeElement?.dataset.action")) !== 'save-dna') throw new Error('Confirmed DNA paste did not open a prefilled workbench.');
  await evaluate("document.querySelector('.dna-modal [data-action=close-modal]').click()");
  if ((await evaluate("getActiveCharacter().dna")) !== clipboardDna) throw new Error('Closing the replacement workbench saved DNA without Save DNA.');
  if (process.env.TEST_LIVE_CLIPBOARD === '1') {
    await command('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'v', code: 'KeyV', windowsVirtualKeyCode: 86, nativeVirtualKeyCode: 86, modifiers: 2 });
    await command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'v', code: 'KeyV', windowsVirtualKeyCode: 86, nativeVirtualKeyCode: 86, modifiers: 2 });
    await delay(150);
    if (!(await evaluate("Boolean(document.querySelector('.crop-modal'))"))) throw new Error('Live Windows clipboard paste did not open the crop dialog.');
    await evaluate("document.querySelector('.crop-modal [data-action=close-modal]').click()");
  }
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',bubbles:true}))");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete]'))"))) throw new Error('Delete did not open its confirmation dialog.');
  await delay(100);
  if ((await evaluate("document.activeElement?.dataset.action")) !== 'confirm-delete') throw new Error('Delete confirmation was not keyboard-focused.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  if (await evaluate("Boolean(document.querySelector('[data-action=confirm-delete]'))")) throw new Error('Escape did not cancel deletion.');
  await evaluate("document.querySelector('[data-quick-tab=notes]').click();document.querySelector('.field-note').click()");
  if (!(await evaluate("Boolean(document.querySelector('#note-input'))"))) throw new Error('Field notes editor did not open.');
  if ((await evaluate("document.querySelector('.note-modal .eyebrow')?.textContent")) !== 'NOTES') throw new Error('Notes modal retained the old Field Notes label.');
  await evaluate("(()=>{const input=document.querySelector('#note-input');input.value='Northern source #Norse, #Warrior campaign note';input.dispatchEvent(new Event('input',{bubbles:true}));})()");
  if ((await evaluate("document.querySelectorAll('#note-highlight .note-tag-token').length")) !== 2) throw new Error('Notes editor did not highlight comma- and space-terminated tags.');
  if ((await evaluate("document.querySelector('#note-tag-count')?.textContent")) !== '2 tags recognized') throw new Error('Notes editor tag count did not update while typing.');
  if ((await evaluate("[...document.querySelectorAll('#note-highlight .note-tag-token')].map(tag=>tag.textContent).join(',')")) !== '#Norse,#Warrior') throw new Error('Notes editor highlighted the wrong tag text.');
  const preservedNoteState = JSON.parse(await evaluate("(()=>{const input=document.querySelector('#note-input');window.__preservedNoteInput=input;render();return JSON.stringify({same:window.__preservedNoteInput===document.querySelector('#note-input'),value:document.querySelector('#note-input').value,tags:document.querySelectorAll('#note-highlight .note-tag-token').length});})()"));
  if (!preservedNoteState.same || preservedNoteState.value !== 'Northern source #Norse, #Warrior campaign note' || preservedNoteState.tags !== 2) throw new Error(`Unrelated render replaced or reset the live notes editor (${JSON.stringify(preservedNoteState)}).`);
  await evaluate("document.querySelector('.note-modal [data-action=save-note]').click()");
  await delay(30);
  if ((await evaluate("getActiveCharacter().tags.join(',')")) !== 'norse,warrior') throw new Error('Saving notes did not synchronize normalized character tags.');
  if ((await evaluate("document.querySelectorAll('.field-note .note-tag-token').length")) !== 2) throw new Error('Saved note tags were not highlighted in the inspector.');
  await evaluate("(()=>{state.query='tag:norse';render();})()");
  if (!(await evaluate(`Boolean(document.querySelector('[data-character-id="${fixtureId}"]'))`))) throw new Error('A note-derived tag was not available to tag search.');
  await evaluate("(()=>{state.query='';render();})()");
  const deletionSourceId = 'smoke-delete-source';
  const legacySharedId = 'smoke-delete-legacy-shared';
  const sourcePortrait = path.join(smokeDataDirectory, 'images', deletionSourceId, 'source.png');
  fs.mkdirSync(path.dirname(sourcePortrait), { recursive: true });
  fs.writeFileSync(sourcePortrait, 'source portrait');
  await evaluate(`(()=>{getGallery().characters.push({id:${JSON.stringify(deletionSourceId)},name:'Deletion Source',title:'',images:[${JSON.stringify(sourcePortrait)}],dna:'',tags:[],created:6,modified:6});state.activeId=${JSON.stringify(deletionSourceId)};render();})()`);
  await evaluate('duplicateSelectedCharacter()');
  const duplicatedPortraitState = JSON.parse(await evaluate(`(()=>{const duplicate=getActiveCharacter();return JSON.stringify({id:duplicate.id,path:duplicate.images[0],source:getGallery().characters.find(character=>character.id===${JSON.stringify(deletionSourceId)}).images[0]});})()`));
  if (!duplicatedPortraitState.path || duplicatedPortraitState.path === duplicatedPortraitState.source || !fs.existsSync(duplicatedPortraitState.path)) throw new Error('Character duplication did not copy portrait files to an independent path.');
  await evaluate("state.focusContext='variant';state.selectedVariantIndex=0;deleteSelectedVariant()");
  if (fs.existsSync(duplicatedPortraitState.path) || !fs.existsSync(sourcePortrait)) throw new Error('Deleting the duplicate portrait removed the original or leaked the copied file.');
  await evaluate(`(()=>{getGallery().characters.push({id:${JSON.stringify(legacySharedId)},name:'Legacy Shared Portrait',title:'',images:[${JSON.stringify(sourcePortrait)}],dna:'',tags:[],created:7,modified:7});state.activeId=${JSON.stringify(deletionSourceId)};render();})()`);
  await evaluate("handleModalAction('confirm-delete')");
  if (!fs.existsSync(sourcePortrait)) throw new Error('Deleting one legacy record removed a portrait still referenced by another record.');
  await evaluate(`state.activeId=${JSON.stringify(legacySharedId)};handleModalAction('confirm-delete')`);
  if (fs.existsSync(sourcePortrait)) throw new Error('Deleting the final portrait reference leaked its image file.');
  const filterFixtureIds = ['smoke-filter-match', 'smoke-filter-partial'];
  await evaluate(`(()=>{getGallery().characters.push({id:${JSON.stringify(filterFixtureIds[0])},name:'Filter Draft Match',title:'',images:[],dna:'',note:'#norse #warrior',tags:['norse','warrior'],created:4,modified:4},{id:${JSON.stringify(filterFixtureIds[1])},name:'Filter Draft Partial',title:'',images:[],dna:'',note:'#norse',tags:['norse'],created:5,modified:5});state.favorites.add(${JSON.stringify(filterFixtureIds[0])});state.favorites.add(${JSON.stringify(filterFixtureIds[1])});render();})()`);
  await evaluate("document.querySelector('[data-action=filters]').click()");
  if (!(await evaluate("Boolean(document.querySelector('#filter-panel'))"))) throw new Error('Filters button did not open the filter panel.');
  const dnaFilterUi = JSON.parse(await evaluate("JSON.stringify({segments:[...document.querySelectorAll('[data-dna-filter]')].map((button)=>button.textContent.trim()),legacyNav:[...document.querySelectorAll('[data-filter=ready],[data-filter=drafts]')].length})"));
  if (JSON.stringify(dnaFilterUi.segments) !== JSON.stringify(['All', 'No DNA']) || dnaFilterUi.legacyNav !== 0) throw new Error(`DNA status controls were not the All and No DNA pair (${JSON.stringify(dnaFilterUi)}).`);
  await evaluate("document.querySelector('[data-dna-filter=drafts]').click()");
  if ((await evaluate("document.querySelector('.view-label strong')?.textContent")) !== 'No DNA') throw new Error('Selecting the No DNA filter did not relabel the current view.');
  await evaluate("document.querySelector('[data-favorite-filter]').click()");
  await evaluate("document.querySelector('[data-filter-tag][value=norse]').click()");
  await evaluate("document.querySelector('[data-filter-tag][value=warrior]').click()");
  const combinedFilterState = JSON.parse(await evaluate("JSON.stringify({visible:[...document.querySelectorAll('.character-card')].map(card=>card.dataset.characterId),count:document.querySelector('.filter-count')?.textContent,footer:document.querySelector('.filter-panel-foot span')?.textContent,dna:state.filters.dna,favorites:state.filters.favorites,tags:[...state.filters.tags].sort()})"));
  if (JSON.stringify(combinedFilterState.visible) !== JSON.stringify([filterFixtureIds[0]])) throw new Error(`Combined filters did not use AND logic (${combinedFilterState.visible.join(', ')}).`);
  if (combinedFilterState.count !== '4' || combinedFilterState.footer !== '1 match' || combinedFilterState.dna !== 'drafts' || !combinedFilterState.favorites || combinedFilterState.tags.join(',') !== 'norse,warrior') throw new Error(`Filter state, badge count, or live match count was incorrect (${JSON.stringify(combinedFilterState)}).`);
  await evaluate("document.querySelector('[data-action=clear-filters]').click()");
  if ((await evaluate("activeFilterCount()")) !== 0 || (await evaluate("Boolean(document.querySelector('.filter-count'))"))) throw new Error('Clear all did not reset every active filter or badge.');
  await evaluate("(()=>{state.query='Filter Draft';render();})()");
  if (await evaluate("Boolean(document.querySelector('.filter-count'))")) throw new Error('Free-text search was incorrectly counted as an archive filter.');
  await evaluate("(()=>{state.query='tags:norse,warrior';render();})()");
  if (!(await evaluate(`Boolean(document.querySelector('[data-character-id="${filterFixtureIds[0]}"]'))`)) || (await evaluate(`Boolean(document.querySelector('[data-character-id="${filterFixtureIds[1]}"]'))`))) throw new Error('Comma-separated tags search did not require every requested tag.');
  await evaluate(`(()=>{state.query='';clearFilters(false);state.filterPanelOpen=false;getGallery().characters=getGallery().characters.filter(character=>!${JSON.stringify(filterFixtureIds)}.includes(character.id));${JSON.stringify(filterFixtureIds)}.forEach(id=>state.favorites.delete(id));render();})()`);
  const scrollFixtureIds = Array.from({ length: 12 }, (_, index) => `smoke-scroll-${index}`);
  await evaluate(`getGallery().characters.push(...${JSON.stringify(scrollFixtureIds)}.map((id,index)=>({id,name:'Scroll Fixture '+index,title:'',images:[],dna:'',tags:[],created:index+10,modified:index+10})));state.sort='custom';render()`);
  await delay(50);
  /* The archive scrolls smoothly, which takes longer on a slow computer. Jump there instead. */
  const scrollLayout = JSON.parse(await evaluate("(()=>{const main=document.querySelector('.main-content');main.scrollTo({top:Math.min(260,main.scrollHeight-main.clientHeight),behavior:'instant'});return JSON.stringify({scrollTop:main.scrollTop,scrollHeight:main.scrollHeight,clientHeight:main.clientHeight,cards:document.querySelectorAll('.character-card').length,view:state.view,gridHeight:document.querySelector('.card-grid')?.getBoundingClientRect().height});})()"));
  const middleScroll = scrollLayout.scrollTop;
  if (middleScroll < 100) throw new Error(`Scroll regression fixture did not create enough card rows (${JSON.stringify(scrollLayout)}).`);
  await evaluate(`document.querySelector('[data-character-id="${scrollFixtureIds[6]}"]').click()`);
  if (Math.abs((await evaluate("document.querySelector('.main-content').scrollTop")) - middleScroll) > 1) throw new Error('Selecting a lower-row card changed the archive scroll position.');
  await evaluate("document.querySelector('.card-grid').click()");
  if (await evaluate("Boolean(document.querySelector('.inspector-title'))")) throw new Error('Blank archive space did not clear character selection.');
  if (Math.abs((await evaluate("document.querySelector('.main-content').scrollTop")) - middleScroll) > 1) throw new Error('Clearing selection changed the archive scroll position.');
  const bottomScroll = await evaluate("(()=>{const main=document.querySelector('.main-content');main.scrollTo({top:main.scrollHeight,behavior:'instant'});return main.scrollTop;})()");
  await evaluate(`document.querySelector('[data-character-id="${scrollFixtureIds[11]}"]').click()`);
  if (Math.abs((await evaluate("document.querySelector('.main-content').scrollTop")) - bottomScroll) > 1) throw new Error('Selecting a card at the bottom changed the archive scroll position.');
  await evaluate(`getGallery().characters=getGallery().characters.filter(character=>!${JSON.stringify(scrollFixtureIds)}.includes(character.id));state.activeId=null;render();document.querySelector('.main-content').scrollTop=0`);
  await evaluate(`openClipboardDna(${JSON.stringify(clipboardDna)})`);
  if ((await evaluate("document.querySelector('.modal .eyebrow')?.textContent")) !== 'NEW RECORD FROM DNA') throw new Error('Pasting DNA with no selection did not open the DNA character prompt.');
  await evaluate("document.querySelector('#modal-name').value='Clipboard DNA Character';document.querySelector('[data-action=create-character]').click()");
  await delay(50);
  const dnaCreateState = JSON.parse(await evaluate("JSON.stringify({id:state.activeId,name:getActiveCharacter()?.name,dna:getActiveCharacter()?.dna,images:getActiveCharacter()?.images?.length,crop:Boolean(document.querySelector('.crop-modal')),pending:state.pendingDnaSource,ready:Boolean(document.querySelector('[data-character-id=\"'+state.activeId+'\"] .status-dot.ready'))})"));
  if (dnaCreateState.name !== 'Clipboard DNA Character' || dnaCreateState.dna !== clipboardDna || dnaCreateState.images !== 0 || dnaCreateState.crop || dnaCreateState.pending !== null || !dnaCreateState.ready) throw new Error('Clipboard DNA did not create a portrait-empty DNA-ready character.');
  await evaluate("getGallery().characters=getGallery().characters.filter(character=>character.id!==state.activeId);state.activeId=null;render()");
  const clipboardFixtureSource = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
  await evaluate(`openClipboardSource({dataUrl:${JSON.stringify(clipboardFixtureSource)},width:1,height:1})`);
  if ((await evaluate("document.querySelector('.modal .eyebrow')?.textContent")) !== 'NEW RECORD FROM CLIPBOARD') throw new Error('Pasting with no selection did not open the clipboard character prompt.');
  await evaluate("document.querySelector('#modal-name').value='Clipboard Character';document.querySelector('[data-action=create-character]').click()");
  await delay(50);
  const clipboardCreateState = JSON.parse(await evaluate("JSON.stringify({name:getActiveCharacter()?.name,crop:Boolean(document.querySelector('.crop-modal')),source:state.cropSession?.dataUrl,pending:state.pendingPortraitSource})"));
  if (clipboardCreateState.name !== 'Clipboard Character' || !clipboardCreateState.crop || clipboardCreateState.source !== clipboardFixtureSource || clipboardCreateState.pending !== null) throw new Error('Clipboard image did not continue from character creation into the crop window.');
  await evaluate("window.__clipboardFixtureId=state.activeId;document.querySelector('.crop-modal [data-action=close-modal]').click()");
  await evaluate("getGallery().characters=getGallery().characters.filter(character=>character.id!==window.__clipboardFixtureId);state.activeId=null;render()");
  const batchIds = ['smoke-batch-a', 'smoke-batch-b'];
  await evaluate(`getGallery().characters.push({id:${JSON.stringify(batchIds[0])},name:'Batch A',images:[],dna:'',tags:[],created:2,modified:2},{id:${JSON.stringify(batchIds[1])},name:'Batch B',images:[],dna:'',tags:[],created:3,modified:3});render()`);
  await evaluate(`document.querySelector('[data-character-id="${batchIds[0]}"]').click()`);
  await evaluate(`document.querySelector('[data-character-id="${batchIds[1]}"]').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true}))`);
  const ctrlSelection = JSON.parse(await evaluate("JSON.stringify({batch:state.batchMode,ids:[...state.selectedCharacterIds].sort(),active:state.activeId})"));
  if (!ctrlSelection.batch || ctrlSelection.ids.join(',') !== [...batchIds].sort().join(',') || ctrlSelection.active !== null) throw new Error('Ctrl-click did not retain the active character and add a second batch selection.');
  await evaluate("document.querySelector('[data-action=cancel-batch]').click()");
  await evaluate("document.querySelector('[data-action=batch-select]').click()");
  await evaluate(`document.querySelector('[data-character-id="${batchIds[0]}"]').click()`);
  await evaluate(`document.querySelector('[data-character-id="${batchIds[1]}"]').click()`);
  if ((await evaluate("document.querySelectorAll('.character-card.batch-selected').length")) !== 2 || (await evaluate("state.selectedCharacterIds.size")) !== 2) throw new Error('Batch mode did not retain two character selections.');
  const dockSelectionState = JSON.parse(await evaluate("JSON.stringify({mode:document.querySelector('.command-dock')?.classList.contains('selection-mode'),legacy:Boolean(document.querySelector('.selection-bar')),browseHidden:document.querySelector('.dock-browse')?.hidden,selectionHidden:document.querySelector('.dock-selection')?.hidden,count:document.querySelector('.selection-summary strong')?.textContent,selectShown:Boolean(document.querySelector('.dock-selection [data-action=select-all-visible]')),density:document.querySelector('.density-switch')?.dataset.activeView})"));
  if (!dockSelectionState.mode || dockSelectionState.legacy || !dockSelectionState.browseHidden || dockSelectionState.selectionHidden || dockSelectionState.count !== '2' || !dockSelectionState.selectShown || !dockSelectionState.density) throw new Error(`Selection did not morph inside the adaptive command dock (${JSON.stringify(dockSelectionState)}).`);
  await evaluate("document.querySelector('[data-action=delete-batch]').click()");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete-batch]'))"))) throw new Error('Batch delete did not ask for confirmation.');
  await evaluate("document.querySelector('[data-action=confirm-delete-batch]').click()");
  await delay(30);
  if (await evaluate(`${JSON.stringify(batchIds)}.some(id=>getGallery().characters.some(character=>character.id===id))`)) throw new Error('Batch delete did not remove every selected character.');
  if (await evaluate("state.batchMode || state.selectedCharacterIds.size")) throw new Error('Batch selection did not clear after deletion.');
  await evaluate("window.__originalGalleryName=state.activeGallery;state.galleries.push({name:'Smoke Gallery',characters:[]},...Array.from({length:24},(_,index)=>({name:`Overflow Gallery ${index}`,characters:[]})));state.activeGallery='Smoke Gallery';state.sort='recent';render()");
  const collectionScrollState = JSON.parse(await evaluate("(()=>{const list=document.querySelector('.collection-nav');list.scrollTop=list.scrollHeight;return JSON.stringify({scrollable:list.scrollHeight>list.clientHeight,scrolled:list.scrollTop>0,importVisible:document.querySelector('.sidebar-bottom [data-action=import]').getBoundingClientRect().bottom<=document.querySelector('.sidebar').getBoundingClientRect().bottom});})()"));
  if (!collectionScrollState.scrollable || !collectionScrollState.scrolled || !collectionScrollState.importVisible) throw new Error(`Collection navigation did not remain scrollable with reachable utility actions (${JSON.stringify(collectionScrollState)}).`);
  await evaluate("(()=>{const items=[...document.querySelectorAll('.collection-item')];const source=items.find(item=>item.dataset.gallery==='Smoke Gallery');const target=items.find(item=>item.dataset.gallery===window.__originalGalleryName);const rect=target.getBoundingClientRect();const transfer=new DataTransfer();source.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:transfer}));target.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:transfer,clientY:rect.top+1}));target.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:transfer,clientY:rect.top+1}));source.dispatchEvent(new DragEvent('dragend',{bubbles:true,dataTransfer:transfer}));return true;})()");
  await delay(30);
  if ((await evaluate("state.galleries[0].name")) !== 'Smoke Gallery') throw new Error('Collection drag-and-drop did not persist the new order.');
  const keptEqualNames = await evaluate(`(async()=>{const original=state.galleries;const [first,second,other]=['Same','Same','Other'].map(name=>({name,characters:[]}));state.galleries=[first,second,other];await saveCollectionOrder(['Other','Same','Same']);const [a,b,c]=state.galleries;state.galleries=original;render();return a===other&&b===first&&c===second;})()`);
  if (!keptEqualNames) throw new Error('Reordering collections lost one of two with the same name.');
  /* A search shows collections 1 and 10 to 19. The others must keep their places around them. */
  const filteredReorders = await evaluate(`(async () => {
    const original = [...state.galleries];
    const results = [];
    for (const place of ['top', 'bottom']) {
      state.galleries = [...original];
      state.galleryQuery = 'overflow gallery 1';
      render();
      const before = state.galleries.map(gallery => gallery.name);
      const items = [...document.querySelectorAll('.collection-item')];
      const saves = window.__smokeSaveCount || 0;
      const source = items.find(item => item.dataset.gallery === (place === 'top' ? 'Overflow Gallery 19' : 'Overflow Gallery 1'));
      const target = place === 'top' ? items[0] : document.querySelector('.collection-nav');
      const dataTransfer = new DataTransfer();
      const at = { bubbles: true, cancelable: true, dataTransfer, clientX: items[0].getBoundingClientRect().left + 5,
        clientY: place === 'top' ? items[0].getBoundingClientRect().top + 1 : items.at(-1).getBoundingClientRect().bottom + 5 };
      source.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer }));
      target.dispatchEvent(new DragEvent('dragover', at));
      target.dispatchEvent(new DragEvent('drop', at));
      source.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer }));
      await new Promise(resolve => setTimeout(resolve, 60));
      results.push({ place, shownBefore: items.length, before, after: state.galleries.map(gallery => gallery.name),
        shown: [...document.querySelectorAll('.collection-item')].map(item => item.dataset.gallery), saves: (window.__smokeSaveCount || 0) - saves });
    }
    state.galleries = original;
    state.galleryQuery = '';
    render();
    return results;
  })()`);
  for (const { place, shownBefore, before, after, shown, saves } of filteredReorders) {
    const [moved, neighbour, shift] = place === 'top' ? ['Overflow Gallery 19', 'Overflow Gallery 1', 0] : ['Overflow Gallery 1', 'Overflow Gallery 19', 1];
    const expected = before.filter((name) => name !== moved);
    expected.splice(expected.indexOf(neighbour) + shift, 0, moved);
    if (shownBefore !== 11 || shown.at(place === 'top' ? 0 : -1) !== moved || saves !== 1 || JSON.stringify(after) !== JSON.stringify(expected)) {
      throw new Error(`Reordering collections during a search was not saved within the complete list (${JSON.stringify({ place, shownBefore, saves, after, shown })}).`);
    }
  }
  await evaluate("document.querySelector('[data-gallery=\"Smoke Gallery\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}))");
  if (!(await evaluate("document.querySelector('.context-menu')?.textContent.includes('Rename') && document.querySelector('.context-menu')?.textContent.includes('Duplicate') && document.querySelector('.context-menu')?.textContent.includes('Batch select') && document.querySelector('.context-menu')?.textContent.includes('Delete')"))) throw new Error('Collection right-click menu did not expose expected actions.');
  await evaluate("document.querySelector('[data-context-action=rename]').click()");
  if (!(await evaluate("Boolean(document.querySelector('#rename-gallery-name'))"))) throw new Error('Collection rename control did not open its dialog.');
  await evaluate("document.querySelector('#rename-gallery-name').value='Renamed Smoke Gallery';document.querySelector('[data-action=confirm-rename-gallery]').click()");
  await delay(30);
  if ((await evaluate("state.activeGallery")) !== 'Renamed Smoke Gallery') throw new Error('Collection rename did not update the active collection.');
  if ((await evaluate("document.querySelector('.archive-heading h1')?.textContent")) !== 'Renamed Smoke Gallery') throw new Error('Collection rename did not update the archive heading.');
  await evaluate("document.querySelector('[data-gallery=\"Renamed Smoke Gallery\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}));document.querySelector('[data-context-action=duplicate]').click()");
  await until("state.galleries.some(gallery=>gallery.name==='Renamed Smoke Gallery Copy')");
  if (!(await evaluate("state.galleries.some(gallery=>gallery.name==='Renamed Smoke Gallery Copy')"))) throw new Error('Collection context menu did not duplicate the selected collection.');
  await evaluate("document.querySelector('[data-gallery=\"Renamed Smoke Gallery Copy\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}));document.querySelector('[data-context-action=delete]').click();document.querySelector('[data-action=confirm-delete-gallery]').click()");
  await delay(30);
  if (await evaluate("state.galleries.some(gallery=>gallery.name==='Renamed Smoke Gallery Copy')")) throw new Error('Duplicated collection was not deletable.');
  await evaluate("document.querySelector('[data-gallery=\"Renamed Smoke Gallery\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}));document.querySelector('[data-context-action=delete]').click()");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete-gallery]'))"))) throw new Error('Collection delete control did not ask for confirmation.');
  await evaluate("document.querySelector('[data-action=confirm-delete-gallery]').click()");
  await delay(30);
  if (await evaluate("state.galleries.some(gallery=>gallery.name==='Renamed Smoke Gallery')")) throw new Error('Collection deletion did not remove the selected collection.');
  if ((await evaluate("state.activeGallery")) !== (await evaluate("window.__originalGalleryName"))) throw new Error('Collection deletion did not restore a valid active collection.');
  await evaluate("document.querySelector(`[data-gallery=\"${window.__originalGalleryName}\"]`).click();document.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',bubbles:true}))");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete-gallery]'))"))) throw new Error('Delete did not ask to remove the selected collection.');
  await evaluate("document.querySelector('[data-action=close-modal]').click();state.galleries.push({name:'Batch Collection A',characters:[]},{name:'Batch Collection B',characters:[]});render()");
  await evaluate("document.querySelector('[data-gallery=\"Batch Collection A\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}))");
  if (!(await evaluate("Boolean(document.querySelector('[data-context-action=batch-select]'))"))) throw new Error('Collection context menu did not offer Batch select.');
  await evaluate("document.querySelector('[data-context-action=batch-select]').click();document.querySelector('[data-gallery=\"Batch Collection B\"]').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true}))");
  const collectionBatchState = JSON.parse(await evaluate("JSON.stringify({batch:state.galleryBatchMode,names:[...state.selectedGalleryNames].sort(),marked:document.querySelectorAll('.collection-item.batch-selected').length,count:document.querySelector('.collection-batch-count')?.textContent})"));
  if (!collectionBatchState.batch || collectionBatchState.names.join(',') !== 'Batch Collection A,Batch Collection B' || collectionBatchState.marked !== 2 || collectionBatchState.count !== '2') throw new Error(`Collection batch selection did not retain Ctrl-clicked collections and show their count (${JSON.stringify(collectionBatchState)}).`);
  await evaluate("document.querySelector('.main-content').dispatchEvent(new MouseEvent('click',{bubbles:true}))");
  const collectionBatchExitState = JSON.parse(await evaluate("JSON.stringify({batch:state.galleryBatchMode,names:[...state.selectedGalleryNames],marked:document.querySelectorAll('.collection-item.batch-selected').length,count:document.querySelector('.collection-batch-count')?.textContent||''})"));
  if (collectionBatchExitState.batch || collectionBatchExitState.names.length || collectionBatchExitState.marked || collectionBatchExitState.count) throw new Error(`Clicking outside Collections did not leave collection batch selection (${JSON.stringify(collectionBatchExitState)}).`);
  await evaluate("document.querySelector('[data-gallery=\"Batch Collection A\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}));document.querySelector('[data-context-action=batch-select]').click();document.querySelector('[data-gallery=\"Batch Collection B\"]').dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true}))");
  await evaluate("document.querySelector('[data-gallery=\"Batch Collection A\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}))");
  if (!(await evaluate("Boolean(document.querySelector('[data-context-action=delete-selected-galleries]'))"))) throw new Error('Collection batch context menu did not offer Delete selected.');
  await evaluate("document.querySelector('[data-context-action=delete-selected-galleries]').click()");
  if (!(await evaluate("Boolean(document.querySelector('[data-action=confirm-delete-gallery-batch]'))"))) throw new Error('Collection batch deletion did not ask for confirmation.');
  await evaluate("state.filters={dna:'ready',favorites:true,tags:new Set(['rollback'])};state.filterPanelOpen=true;window.__galleryBatchSave=saveLibrary;saveLibrary=async()=>false;document.querySelector('[data-action=confirm-delete-gallery-batch]').click()");
  await delay(30);
  const failedGalleryBatchState = JSON.parse(await evaluate("JSON.stringify({present:state.galleries.filter(gallery=>gallery.name==='Batch Collection A'||gallery.name==='Batch Collection B').map(gallery=>gallery.name).sort(),batch:state.galleryBatchMode,names:[...state.selectedGalleryNames].sort(),filters:{dna:state.filters.dna,favorites:state.filters.favorites,tags:[...state.filters.tags],open:state.filterPanelOpen}})"));
  if (failedGalleryBatchState.present.join(',') !== 'Batch Collection A,Batch Collection B' || !failedGalleryBatchState.batch || failedGalleryBatchState.names.join(',') !== 'Batch Collection A,Batch Collection B' || failedGalleryBatchState.filters.dna !== 'ready' || !failedGalleryBatchState.filters.favorites || failedGalleryBatchState.filters.tags.join(',') !== 'rollback' || !failedGalleryBatchState.filters.open) throw new Error(`Failed collection batch deletion did not restore gallery and filter state (${JSON.stringify(failedGalleryBatchState)}).`);
  await evaluate("saveLibrary=window.__galleryBatchSave;document.querySelector('[data-gallery=\"Batch Collection A\"]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:180,clientY:300}));document.querySelector('[data-context-action=delete-selected-galleries]').click()");
  await evaluate("document.querySelector('[data-action=confirm-delete-gallery-batch]').click()");
  await delay(30);
  if (await evaluate("state.galleries.some(gallery=>gallery.name==='Batch Collection A'||gallery.name==='Batch Collection B') || state.galleryBatchMode || state.selectedGalleryNames.size")) throw new Error('Collection batch deletion did not remove the selected collections.');
  await evaluate(`state.galleries=state.galleries.filter(gallery=>!gallery.name.startsWith('Overflow Gallery'));state.galleries.push({name:'Transfer Target',sortMode:'recent',characters:[]});state.activeGallery=window.__originalGalleryName;clearFilters(false);state.filterPanelOpen=false;getGallery().sortMode='custom';state.sort='custom';resetSelection(${JSON.stringify(fixtureId)});render()`);
  await evaluate(`document.querySelector('[data-character-id=${JSON.stringify(fixtureId)}]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))`);
  if (!(await evaluate("Boolean(document.querySelector('[data-context-action=transfer]'))"))) throw new Error('Character context menu did not offer Move / Copy.');
  await evaluate("document.querySelector('[data-context-action=transfer]').click()");
  const transferModalState = JSON.parse(await evaluate("(()=>{const select=document.querySelector('#transfer-gallery');const style=getComputedStyle(select);return JSON.stringify({hasActions:Boolean(select&&document.querySelector('[data-action=copy-character]')&&document.querySelector('[data-action=move-character]')),hint:document.querySelector('.modal-copy')?.textContent,background:style.backgroundColor,color:style.color,fontSize:parseFloat(style.fontSize),colorScheme:style.colorScheme});})()"));
  if (!transferModalState.hasActions || !transferModalState.hint.includes('duplicates it in the destination') || !transferModalState.hint.includes('Move deletes') || transferModalState.background !== 'rgb(255, 255, 255)' || transferModalState.color !== 'rgb(28, 29, 36)' || transferModalState.fontSize < 12 || transferModalState.colorScheme !== 'light') throw new Error(`Record transfer modal did not provide themed, clear Copy and Move choices (${JSON.stringify(transferModalState)}).`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  if (await evaluate("Boolean(document.querySelector('#transfer-gallery')) || state.transferCharacterIds.length")) throw new Error('Escape did not clear the pending record transfer state.');
  await evaluate("state.preview=true;showManageModal()");
  if (!(await evaluate("document.querySelector('[data-action=transfer-character]')?.disabled"))) throw new Error('Preview record management left Move / Copy enabled even though transfers are unavailable.');
  if (await evaluate("document.querySelector('[data-action=customize-appearance]')?.disabled")) throw new Error('Preview record management disabled appearance customization while presenting it as an action.');
  await evaluate("document.querySelector('[data-action=customize-appearance]').click()");
  if (!(await evaluate("Boolean(document.querySelector('.appearance-modal'))"))) throw new Error('Preview record appearance button did not open the appearance editor.');
  await evaluate("document.querySelector('[data-appearance-field=nameColor] [data-appearance-color=\"#df966d\"]').click();document.querySelector('[data-action=save-appearance]').click()");
  if (!(await evaluate("getActiveCharacter().nameColor==='#df966d' && document.querySelector('.toast.success')?.textContent.includes('Preview')"))) throw new Error('Preview appearance customization did not apply for the current session.');
  await evaluate("delete getActiveCharacter().nameColor;delete getActiveCharacter().titleGlowColor;state.preview=false;render()");
  await evaluate(`showTransferCharacterModal([${JSON.stringify(fixtureId)}])`);
  await evaluate("document.querySelector('#transfer-gallery').value='Transfer Target';document.querySelector('[data-action=copy-character]').click()");
  await delay(30);
  const copyTransferState = JSON.parse(await evaluate("(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');return JSON.stringify({source:source.characters.map(character=>character.id),sourceImages:source.characters.find(character=>character.id===state.activeId)?.images,target:target.characters.map(character=>character.id),targetImages:target.characters[0]?.images,active:state.activeGallery});})()"));
  if (!copyTransferState.source.length || copyTransferState.target.length !== 1 || copyTransferState.source.includes(copyTransferState.target[0]) || JSON.stringify(copyTransferState.sourceImages) !== JSON.stringify(copyTransferState.targetImages) || copyTransferState.active !== (await evaluate('window.__originalGalleryName'))) throw new Error(`Copying a record did not retain the source and portrait references (${JSON.stringify(copyTransferState)}).`);
  if ((await evaluate("(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');const copied=target.characters.pop();return cleanupUnusedPortraits(copied.images);})()")) !== 0) throw new Error('Deleting a copied record attempted to remove portraits still referenced by its source record.');
  await evaluate(`resetSelection(${JSON.stringify(fixtureId)});showTransferCharacterModal()`);
  await evaluate("document.querySelector('#transfer-gallery').value='Transfer Target';document.querySelector('[data-action=move-character]').click()");
  await delay(30);
  const moveTransferState = JSON.parse(await evaluate(`(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');return JSON.stringify({source:source.characters.map(character=>character.id),target:target.characters.map(character=>character.id),active:state.activeGallery,activeId:state.activeId,sort:state.sort,sortTrigger:document.querySelector('[data-action=sort-menu]')?.dataset.sortValue});})()`));
  if (moveTransferState.source.includes(fixtureId) || !moveTransferState.target.includes(fixtureId) || moveTransferState.active !== (await evaluate('window.__originalGalleryName')) || moveTransferState.activeId !== null || moveTransferState.sort !== 'custom' || moveTransferState.sortTrigger !== 'custom') throw new Error(`Moving a record changed the current collection or its sort state (${JSON.stringify(moveTransferState)}).`);
  await evaluate(`window.__movedCharacterId=${JSON.stringify(fixtureId)}`);
  const batchTransferIds = ['smoke-transfer-batch-a', 'smoke-transfer-batch-b'];
  await evaluate(`(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);source.characters.push(...${JSON.stringify(batchTransferIds)}.map((id,index)=>({id,name:\`Batch Transfer \${index + 1}\`,images:[],dna:'',tags:[],created:index,modified:index})),{id:'smoke-transfer-unselected',name:'Unselected Transfer',images:[],dna:'',tags:[],created:3,modified:3});startBatchSelection();state.selectedCharacterIds=new Set(${JSON.stringify(batchTransferIds)});render();})()`);
  await evaluate("document.querySelector('[data-character-id=smoke-transfer-unselected]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))");
  if ((await evaluate("[...state.selectedCharacterIds].join(',')")) !== 'smoke-transfer-unselected') throw new Error('Batch right-click on an unselected record did not replace the selection.');
  await evaluate(`state.selectedCharacterIds=new Set(${JSON.stringify(batchTransferIds)});render()`);
  await evaluate(`document.querySelector('[data-character-id=${JSON.stringify(batchTransferIds[0])}]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))`);
  const batchMenuState = JSON.parse(await evaluate("(()=>{const menu=document.querySelector('.context-menu');return JSON.stringify({heading:menu?.querySelector('p')?.textContent,transfer:Boolean(menu?.querySelector('[data-context-action=transfer]')),selected:[...state.selectedCharacterIds].sort()});})()"));
  if (batchMenuState.heading !== '2 RECORDS SELECTED' || !batchMenuState.transfer || batchMenuState.selected.join(',') !== batchTransferIds.join(',')) throw new Error(`Batch right-click did not preserve the selected records and offer Move / Copy (${JSON.stringify(batchMenuState)}).`);
  await evaluate("document.querySelector('[data-context-action=transfer]').click();document.querySelector('#transfer-gallery').value='Transfer Target';document.querySelector('[data-action=copy-character]').click()");
  await delay(30);
  const batchCopyState = JSON.parse(await evaluate(`(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');return JSON.stringify({source:source.characters.map(character=>character.id),target:target.characters.map(character=>character.id),batch:state.batchMode,selected:[...state.selectedCharacterIds].sort()});})()`));
  if (!batchTransferIds.every((id)=>batchCopyState.source.includes(id)) || batchTransferIds.some((id)=>batchCopyState.target.includes(id)) || batchCopyState.target.length !== 3 || !batchCopyState.batch || batchCopyState.selected.join(',') !== batchTransferIds.join(',')) throw new Error(`Batch copy did not retain the source selection and create independent destination records (${JSON.stringify(batchCopyState)}).`);
  await evaluate(`document.querySelector('[data-character-id=${JSON.stringify(batchTransferIds[0])}]').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-context-action=transfer]').click();document.querySelector('#transfer-gallery').value='Transfer Target';document.querySelector('[data-action=move-character]').click()`);
  await delay(30);
  const batchMoveState = JSON.parse(await evaluate(`(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');return JSON.stringify({source:source.characters.map(character=>character.id),target:target.characters.map(character=>character.id),active:state.activeGallery,sort:state.sort,batch:state.batchMode,selected:state.selectedCharacterIds.size});})()`));
  if (batchTransferIds.some((id)=>batchMoveState.source.includes(id)) || !batchTransferIds.every((id)=>batchMoveState.target.includes(id)) || batchMoveState.active !== (await evaluate('window.__originalGalleryName')) || batchMoveState.sort !== 'custom' || batchMoveState.batch || batchMoveState.selected) throw new Error(`Batch move did not preserve the source view and relocate every selected record (${JSON.stringify(batchMoveState)}).`);
  await evaluate(`getGallery().characters=getGallery().characters.filter(character=>!${JSON.stringify([...batchTransferIds, 'smoke-transfer-unselected'])}.includes(character.id));state.galleries.find(gallery=>gallery.name==='Transfer Target').characters=state.galleries.find(gallery=>gallery.name==='Transfer Target').characters.filter(character=>!character.name.startsWith('Batch Transfer'));cancelBatchSelection(false);render()`);
  await evaluate("(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);source.characters.push({id:'smoke-transfer-rollback',name:'Rollback Fixture',images:[],dna:'',tags:[],created:1,modified:1});state.activeGallery=source.name;resetSelection('smoke-transfer-rollback');window.__transferSaveLibrary=saveLibrary;saveLibrary=async()=>false;showTransferCharacterModal();})()");
  await evaluate("document.querySelector('#transfer-gallery').value='Transfer Target';document.querySelector('[data-action=move-character]').click()");
  await delay(30);
  const failedMoveState = JSON.parse(await evaluate("(()=>{const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');return JSON.stringify({source:source.characters.map(character=>character.id),target:target.characters.map(character=>character.id),active:state.activeGallery,activeId:state.activeId});})()"));
  if (!failedMoveState.source.includes('smoke-transfer-rollback') || failedMoveState.source.at(-1) !== 'smoke-transfer-rollback' || failedMoveState.target.includes('smoke-transfer-rollback') || failedMoveState.active !== (await evaluate('window.__originalGalleryName')) || failedMoveState.activeId !== 'smoke-transfer-rollback') throw new Error(`Failed record moves did not restore the source collection and selection (${JSON.stringify(failedMoveState)}).`);
  await evaluate("saveLibrary=window.__transferSaveLibrary;getGallery().characters=getGallery().characters.filter(character=>character.id!=='smoke-transfer-rollback');render()");
  await evaluate("showGalleryModal();document.querySelector('#modal-gallery-name').value='Transfer Target';document.querySelector('[data-action=create-gallery]').click()");
  if (!(await evaluate("document.querySelector('.toast.info')?.textContent.includes('already exists') && Boolean(document.querySelector('#modal-gallery-name'))"))) throw new Error('Duplicate collection creation did not explain the name conflict.');
  await evaluate("document.querySelector('[data-action=close-modal]').click();showImportModal('smoke-folder','Transfer Target');document.querySelector('[data-action=create-import]').click()");
  if (!(await evaluate("document.querySelector('.toast.info')?.textContent.includes('already exists') && Boolean(document.querySelector('#modal-import-name'))"))) throw new Error('Duplicate collection import did not explain the name conflict.');
  await evaluate("document.querySelector('[data-action=close-modal]').click();const source=state.galleries.find(gallery=>gallery.name===window.__originalGalleryName);const target=state.galleries.find(gallery=>gallery.name==='Transfer Target');const moved=target.characters.find(character=>character.id===window.__movedCharacterId);if(moved)source.characters.push(moved);state.galleries=state.galleries.filter(gallery=>gallery!==target);state.activeGallery=window.__originalGalleryName;resetSelection();render()");
  const longCollectionName = 'L'.repeat(110);
  const overlongCollectionName = 'O'.repeat(121);
  const collectionInputContract = JSON.parse(await evaluate(`(()=>{showGalleryModal();const input=document.querySelector('#modal-gallery-name');const maximum=input.maxLength;input.value=${JSON.stringify(overlongCollectionName)};document.querySelector('[data-action=create-gallery]').click();const rejected=Boolean(state.modal)&&!state.galleries.some(gallery=>gallery.name===${JSON.stringify(overlongCollectionName)})&&document.querySelector('.toast.info')?.textContent.includes('120');input.value=${JSON.stringify(longCollectionName)};document.querySelector('[data-action=create-gallery]').click();return JSON.stringify({maximum,rejected});})()`));
  await delay(30);
  if (collectionInputContract.maximum !== 120 || !collectionInputContract.rejected || !(await evaluate(`state.activeGallery===${JSON.stringify(longCollectionName)}&&getGallery().characters.length===0`))) throw new Error(`Collection creation did not enforce the shared 120-character limit (${JSON.stringify(collectionInputContract)}).`);
  const renameLengthGuard = JSON.parse(await evaluate(`(()=>{showRenameGalleryModal();const input=document.querySelector('#rename-gallery-name');const maximum=input.maxLength;input.value=${JSON.stringify(overlongCollectionName)};document.querySelector('[data-action=confirm-rename-gallery]').click();return JSON.stringify({maximum,rejected:state.activeGallery===${JSON.stringify(longCollectionName)}&&Boolean(input)&&document.querySelector('.toast.info')?.textContent.includes('120')});})()`));
  if (renameLengthGuard.maximum !== 120 || !renameLengthGuard.rejected) throw new Error(`Collection rename accepted an overlong name (${JSON.stringify(renameLengthGuard)}).`);
  await evaluate("document.querySelector('[data-action=close-modal]').click()");
  const importLengthGuard = JSON.parse(await evaluate(`(()=>{showImportModal('smoke-folder',${JSON.stringify(longCollectionName)});const input=document.querySelector('#modal-import-name');const maximum=input.maxLength;input.value=${JSON.stringify(overlongCollectionName)};document.querySelector('[data-action=create-import]').click();return JSON.stringify({maximum,rejected:Boolean(state.modal)&&Boolean(input)&&document.querySelector('.toast.info')?.textContent.includes('120')});})()`));
  if (importLengthGuard.maximum !== 120 || !importLengthGuard.rejected) throw new Error(`Collection import accepted an overlong name (${JSON.stringify(importLengthGuard)}).`);
  await evaluate("document.querySelector('[data-action=close-modal]').click()");
  const inlineLengthGuard = JSON.parse(await evaluate(`(async()=>{startInlineGalleryRename();const input=document.querySelector('#gallery-name-input');const maximum=input.maxLength;input.value=${JSON.stringify(overlongCollectionName)};await finishInlineGalleryRename(input);const result={maximum,rejected:state.activeGallery===${JSON.stringify(longCollectionName)}&&document.activeElement===input&&input.dataset.finished!=='true'&&document.querySelector('.toast.info')?.textContent.includes('120')};input.dataset.cancelled='true';input.blur();return JSON.stringify(result);})()`));
  await delay(30);
  if (inlineLengthGuard.maximum !== 120 || !inlineLengthGuard.rejected) throw new Error(`Inline collection rename accepted an overlong name (${JSON.stringify(inlineLengthGuard)}).`);
  const generatedCollectionName = await evaluate(`(()=>{const maximumName='M'.repeat(120);state.galleries.push({name:maximumName,characters:[]});const generated=uniqueCollectionName(maximumName+' Copy');state.galleries=state.galleries.filter(gallery=>gallery.name!==maximumName);return generated;})()`);
  if (generatedCollectionName.length > 120 || generatedCollectionName === 'M'.repeat(120) || !generatedCollectionName.endsWith('(2)')) throw new Error(`Collection duplication generated an invalid or colliding name (${generatedCollectionName.length}).`);
  await evaluate(`state.galleries=state.galleries.filter(gallery=>gallery.name!==${JSON.stringify(longCollectionName)});state.activeGallery=window.__originalGalleryName;state.sort='custom';state.galleryRenameSource=null;resetSelection();render()`);
  await evaluate("document.querySelector('.character-card').click()");
  await evaluate("document.querySelector('.character-card').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))");
  if (!(await evaluate("document.querySelector('.context-menu')?.textContent.includes('Manage record') && document.querySelector('.context-menu')?.textContent.includes('Duplicate') && document.querySelector('.context-menu')?.textContent.includes('Delete')"))) throw new Error('Character right-click menu did not expose expected actions.');
  if (!(await evaluate("state.activeId===document.querySelector('.character-card')?.dataset.characterId && document.querySelector('.inspector-title h2')?.textContent===document.querySelector('.character-card h3')?.textContent"))) throw new Error('Character right-click did not synchronize the active inspector record.');
  await evaluate("document.querySelector('[data-context-action=manage]').click()");
  if (await evaluate("Boolean(document.querySelector('.context-menu'))")) throw new Error('Opening a context action modal left the context menu mounted.');
  await evaluate("document.querySelector('[data-action=close-modal]').click()");
  await evaluate("document.querySelector('.character-card').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))");
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  if (await evaluate("Boolean(document.querySelector('.context-menu'))")) throw new Error('Escape did not close the context menu.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'n',ctrlKey:true,bubbles:true}))");
  if (!(await evaluate("Boolean(document.querySelector('#modal-name'))"))) throw new Error('Ctrl+N did not open the new-character dialog.');
  await evaluate("document.querySelector('.modal [data-action=close-modal]').click()");
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'f',ctrlKey:true,bubbles:true}))");
  await delay(30);
  if ((await evaluate("document.activeElement?.id")) !== 'search-input') throw new Error('Ctrl+F did not focus archive search.');
   if (!(await evaluate("typeof window.galleryDesktop.readClipboardImage === 'function' && typeof window.galleryDesktop.readClipboardText === 'function' && typeof window.galleryDesktop.prepareImageData === 'function' && typeof window.galleryDesktop.saveCroppedImage === 'function' && typeof window.galleryDesktop.releaseImageSource === 'function' && typeof window.galleryDesktop.listCaptureSources === 'function' && typeof window.galleryDesktop.armCapture === 'function' && typeof window.galleryDesktop.setCaptureStatus === 'function' && typeof window.galleryDesktop.finishCapture === 'function' && typeof window.galleryDesktop.completeCapture === 'function' && typeof window.galleryDesktop.appendCaptureFrame === 'undefined' && typeof window.galleryDesktop.releaseCapture === 'function' && typeof window.galleryDesktop.startCursorlessCapture === 'function' && typeof window.galleryDesktop.stopCursorlessCapture === 'function' && typeof window.galleryDesktop.onCursorlessCaptureFrame === 'function' && typeof window.galleryDesktop.onCaptureToggle === 'function' && typeof window.galleryDesktop.onPasteImage === 'function' && typeof window.galleryDesktop.exportGallery === 'function' && typeof window.galleryDesktop.duplicateGallery === 'function' && typeof window.galleryDesktop.duplicateCharacter === 'function'"))) throw new Error('Native clipboard, WebM capture, and gallery transfer bridge was not exposed.');
  if (!(await evaluate("(()=>{const result=window.galleryDesktop.readClipboardText();return typeof result?.then==='function';})()"))) throw new Error('Clipboard text bridge did not return asynchronously.');
  if (!(await evaluate("portraitMarkup({name:'Blank character'},'card').includes('portrait-placeholder')"))) throw new Error('Missing portraits did not use the generic silhouette.');
  await evaluate("showCropModal({dataUrl:'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',width:1,height:1})");
  await delay(50);
  if ((await evaluate("document.querySelector('.crop-modal .eyebrow')?.textContent")) !== 'ADJUST IMAGE POSITION') throw new Error('Clipboard crop dialog did not open.');
  await evaluate("document.querySelector('#crop-stage').dispatchEvent(new WheelEvent('wheel',{bubbles:true,cancelable:true,deltaY:-100}))");
  const wheelZoomIn = JSON.parse(await evaluate("JSON.stringify({slider:document.querySelector('#crop-zoom').value,label:document.querySelector('#crop-zoom-value').textContent,zoom:state.cropSession.zoom})"));
  if (wheelZoomIn.slider !== '110' || wheelZoomIn.label !== '110%' || wheelZoomIn.zoom !== 1.1) throw new Error(`Mouse wheel zoom-in did not synchronize the crop controls (${JSON.stringify(wheelZoomIn)}).`);
  const preservedCropState = JSON.parse(await evaluate("(()=>{window.__preservedCropStage=document.querySelector('#crop-stage');render();return JSON.stringify({same:window.__preservedCropStage===document.querySelector('#crop-stage'),slider:document.querySelector('#crop-zoom').value,zoom:state.cropSession.zoom});})()"));
  if (!preservedCropState.same || preservedCropState.slider !== '110' || preservedCropState.zoom !== 1.1) throw new Error(`Unrelated render replaced or reset the live crop editor (${JSON.stringify(preservedCropState)}).`);
  await evaluate("document.querySelector('#crop-stage').dispatchEvent(new WheelEvent('wheel',{bubbles:true,cancelable:true,deltaY:100}))");
  if ((await evaluate("document.querySelector('#crop-zoom').value")) !== '100' || (await evaluate("state.cropSession.zoom")) !== 1) throw new Error('Mouse wheel zoom-out did not synchronize the crop controls.');
  await evaluate("document.querySelector('.crop-modal [data-action=close-modal]').click()");
  const appendRollback = JSON.parse(await evaluate("(async()=>{const character={id:'smoke-append-rollback',name:'Rollback portrait'};getGallery().characters.push(character);const previousSave=saveLibrary;saveLibrary=async()=>false;const saved=await appendPortrait(character,{path:state.dataDirectory+'/images/smoke-append-rollback/missing.webm',url:'file:///missing.webm'},'unused',true);saveLibrary=previousSave;getGallery().characters=getGallery().characters.filter(item=>item!==character);return JSON.stringify({saved,images:Object.hasOwn(character,'images'),variants:Object.hasOwn(character,'variants'),modified:Object.hasOwn(character,'modified'),cover:Object.hasOwn(character,'coverIndex'),imageUrl:Object.hasOwn(character,'_imageUrl'),mapped:state.imageUrls.has(character.id)})})()"));
  if (appendRollback.saved || appendRollback.images || appendRollback.variants || appendRollback.modified || appendRollback.cover || appendRollback.imageUrl || appendRollback.mapped) throw new Error(`Failed portrait append did not restore the exact character state (${JSON.stringify(appendRollback)}).`);
  await evaluate("showManageModal();document.querySelector('[data-action=capture-live-portrait]').click()");
  await evaluate("new Promise((resolve,reject)=>{const deadline=Date.now()+5000;const until=()=>{if(state.captureSession?.phase!=='loading')return resolve();if(Date.now()>=deadline)return reject(new Error('Live capture source loading timed out.'));setTimeout(until,25);};until();})");
  const captureModalState = JSON.parse(await evaluate("JSON.stringify({open:Boolean(document.querySelector('.capture-modal')),eyebrow:document.querySelector('.capture-modal .eyebrow')?.textContent,session:Boolean(state.captureSession),shortcut:document.querySelector('#capture-shortcut')?.value,options:document.querySelectorAll('#capture-shortcut option').length,sources:state.captureSession?.sources.length||0,empty:document.querySelector('#capture-status')?.textContent.includes('No visible Crusader Kings III window')})"));
  if (!captureModalState.open || captureModalState.eyebrow !== 'LIVE CK3 PORTRAIT' || !captureModalState.session || captureModalState.shortcut !== 'CommandOrControl+Alt+G' || captureModalState.options !== 4 || (!captureModalState.empty && !captureModalState.sources)) throw new Error(`Live CK3 capture modal did not present a valid source-selection state (${JSON.stringify(captureModalState)}).`);
  await evaluate("const shortcut=document.querySelector('#capture-shortcut');shortcut.value='CommandOrControl+Shift+R';shortcut.dispatchEvent(new Event('change',{bubbles:true}));");
  if ((await evaluate("state.captureSession?.shortcut")) !== 'CommandOrControl+Shift+R') throw new Error('Live CK3 capture shortcut selection did not update the armed shortcut choice.');
  await evaluate("document.querySelector('.capture-modal [data-action=close-modal]').click()");
  if (await evaluate("Boolean(state.captureSession) || Boolean(document.querySelector('.capture-modal'))")) throw new Error('Canceling the live CK3 capture modal retained capture state.');
  const precisionFrameMarkup = JSON.parse(await evaluate("(()=>{state.captureSession={sources:[],selectedSourceId:'smoke',stream:null,phase:'ready',frames:0,encodedFrames:0,timer:null,sessionId:'smoke-frame-session',shortcut:'CommandOrControl+Alt+G',crop:{x:120,y:75,size:400}};renderLiveCaptureModal();const selection=document.querySelector('#capture-selection');const output=document.querySelector('#capture-output');const result={handles:selection?.querySelectorAll('[data-capture-handle]').length,output:[output?.width,output?.height],reset:Boolean(document.querySelector('[data-action=capture-reset]')),center:Boolean(document.querySelector('[data-action=capture-center]')),draw:Boolean(document.querySelector('[data-action=capture-draw]')),numbers:document.querySelectorAll('[data-capture-coordinate]').length,focusable:selection?.tabIndex===0,role:selection?.getAttribute('role'),shortcutDisabled:document.querySelector('#capture-shortcut')?.disabled,live:document.querySelector('#capture-status')?.getAttribute('aria-live')};state.captureSession=null;state.modal=null;render('modal');return JSON.stringify(result)})()"));
  if (precisionFrameMarkup.handles !== 4 || JSON.stringify(precisionFrameMarkup.output) !== '[450,450]' || !precisionFrameMarkup.reset || !precisionFrameMarkup.center || !precisionFrameMarkup.draw || precisionFrameMarkup.numbers !== 3 || !precisionFrameMarkup.focusable || precisionFrameMarkup.role !== 'group' || !precisionFrameMarkup.shortcutDisabled || precisionFrameMarkup.live !== 'polite') throw new Error(`Live capture did not expose the precision frame controls (${JSON.stringify(precisionFrameMarkup)}).`);
  const persistedCaptureState = JSON.parse(await evaluate("(async()=>{state.captureSession={sources:[],selectedSourceId:'smoke',stream:null,phase:'ready',frames:0,timer:null,sessionId:'smoke-capture-session',shortcut:'CommandOrControl+Alt+G',crop:{x:120,y:75,size:400}};renderLiveCaptureModal();const video=document.querySelector('#capture-video');const originalDraw=drawLiveCaptureFrame;drawLiveCaptureFrame=()=>true;await toggleLiveCapture('smoke-capture-session');drawLiveCaptureFrame=originalDraw;const result={sameVideo:video===document.querySelector('#capture-video'),crop:state.captureSession.crop,phase:state.captureSession.phase,stop:Boolean(document.querySelector('[data-action=capture-stop]'))};clearInterval(state.captureSession.timer);state.captureSession.encoder.close();state.captureSession=null;state.modal=null;render('modal');return JSON.stringify(result)})()"));
  if (!persistedCaptureState.sameVideo || persistedCaptureState.phase !== 'recording' || !persistedCaptureState.stop || JSON.stringify(persistedCaptureState.crop) !== JSON.stringify({ x: 120, y: 75, size: 400 })) throw new Error(`Starting live capture replaced the preview or reset its selected crop (${JSON.stringify(persistedCaptureState)}).`);
  const staticClipboardFixtures = [
    { name: 'small.png', type: 'image/png', width: 6, height: 4, base64: 'iVBORw0KGgoAAAANSUhEUgAAAAYAAAAECAIAAAAiZtkUAAAAFElEQVR4nGNUaHjAgAqY0PhECwEAb7wBiIfmw6sAAAAASUVORK5CYII=' },
    { name: 'small.jpg', type: 'image/jpeg', width: 6, height: 4, base64: '/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAAEAAYDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDNooor7k+NP//Z' },
    { name: 'small.bmp', type: 'image/bmp', width: 6, height: 4, base64: 'Qk2GAAAAAAAAADYAAAAoAAAABgAAAAQAAAABABgAAAAAAFAAAADEDgAAxA4AAAAAAAAAAAAA4IAg4IAg4IAg4IAg4IAg4IAgAADggCDggCDggCDggCDggCDggCAAAOCAIOCAIOCAIOCAIOCAIOCAIAAA4IAg4IAg4IAg4IAg4IAg4IAgAAA=' },
    { name: 'small.webp', type: 'image/webp', width: 6, height: 4, base64: 'UklGRjoAAABXRUJQVlA4IC4AAAAQAgCdASoGAAQAAUAmJaACdLoB+AH4AAPIAP7paR/7B0wZc/xXv/U4EngP35gA' },
    { name: 'oriented.jpg', type: 'image/jpeg', width: 4, height: 6, base64: '/9j/4AAQSkZJRgABAQAAAQABAAD/4QAiRXhpZgAATU0AKgAAAAgAAQESAAMAAAABAAYAAAAAAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAAEAAYDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwBKKKK+PPvT/9k=' },
  ];
  await evaluate("state.activeId='smoke-base-a';render()");
  for (const fixture of staticClipboardFixtures) {
    const staticCropState = JSON.parse(await evaluate(`(async()=>{const bytes=Uint8Array.from(atob(${JSON.stringify(fixture.base64)}),character=>character.charCodeAt(0));await openClipboardFile(new File([bytes],${JSON.stringify(fixture.name)},{type:${JSON.stringify(fixture.type)}}));const image=document.querySelector('#crop-source');await image.decode();return JSON.stringify({width:state.cropSession?.sourceWidth,height:state.cropSession?.sourceHeight,animated:state.cropSession?.animated,naturalWidth:image.naturalWidth,naturalHeight:image.naturalHeight,renderedWidth:parseFloat(image.style.width),renderedHeight:parseFloat(image.style.height),baseScale:state.cropSession?.baseScale});})()`));
    if (staticCropState.width !== fixture.width || staticCropState.height !== fixture.height || staticCropState.animated !== false || staticCropState.naturalWidth !== fixture.width || staticCropState.naturalHeight !== fixture.height || staticCropState.renderedWidth !== fixture.width * staticCropState.baseScale || staticCropState.renderedHeight !== fixture.height * staticCropState.baseScale) throw new Error(`${fixture.name} did not produce correctly oriented static crop dimensions (${JSON.stringify(staticCropState)}).`);
    await evaluate("document.querySelector('.crop-modal [data-action=close-modal]').click()");
    if (await evaluate("Boolean(state.cropSession) || Boolean(document.querySelector('.crop-modal'))")) throw new Error(`${fixture.name} crop session did not close cleanly.`);
  }
  await evaluate(`(async()=>{const bytes=await (await fetch(${JSON.stringify(animatedGifDataUrl)})).arrayBuffer();await openClipboardFile(new File([bytes],'animated.gif',{type:'image/gif'}));})()`);
  await delay(50);
  const animatedCropState = JSON.parse(await evaluate("JSON.stringify({animated:state.cropSession?.animated,frames:state.cropSession?.frames,format:state.cropSession?.format,label:document.querySelector('.crop-footer>span')?.textContent,sourceId:state.cropSession?.sourceId,preview:document.querySelector('#crop-source')?.src})"));
  if (!animatedCropState.animated || animatedCropState.frames !== 2 || animatedCropState.format !== 'gif' || !animatedCropState.label?.includes('animated GIF · 2 frames') || !animatedCropState.preview?.startsWith('file:') || animatedCropState.preview === animatedGifDataUrl) throw new Error(`Animated clipboard GIF did not open a frame-preserving staged crop session (${JSON.stringify(animatedCropState)}).`);
  const animatedPreviewPath = fileURLToPath(animatedCropState.preview);
  if (!fs.existsSync(animatedPreviewPath)) throw new Error('Animated clipboard GIF preview was not staged from its inspected snapshot.');
  await evaluate("document.querySelector('.crop-modal [data-action=close-modal]').click()");
  await delay(50);
  if (await evaluate(`window.galleryDesktop.releaseImageSource(${JSON.stringify(animatedCropState.sourceId)})`)) throw new Error('Canceling an animated crop leaked its staged source.');
  if (fs.existsSync(animatedPreviewPath)) throw new Error('Canceling an animated crop leaked its staged preview file.');
  const rejectedSourceId = await evaluate(`(async()=>{const character=getActiveCharacter();const original=character.images;character.images=Array.from({length:MAX_PORTRAIT_VARIANTS},(_,index)=>String(index));const source=await window.galleryDesktop.prepareImageData(${JSON.stringify(animatedGifDataUrl)});openClipboardSource(source);character.images=original;return source.sourceId;})()`);
  await delay(50);
  if (await evaluate(`window.galleryDesktop.releaseImageSource(${JSON.stringify(rejectedSourceId)})`)) throw new Error('Rejecting an animated crop at the portrait limit leaked its staged source.');
  await evaluate(`(async()=>{const bytes=await (await fetch(${JSON.stringify(animatedGifDataUrl)})).arrayBuffer();await openClipboardFile(new File([bytes],'animated.gif',{type:'image/gif'}));await saveCroppedPortrait();})()`);
  const savedAnimatedPath = await evaluate("getActiveCharacter().images[0]");
  if (!savedAnimatedPath?.endsWith('.gif') || !fs.existsSync(savedAnimatedPath)) throw new Error('Saving an animated crop did not create a GIF portrait file.');
  const savedAnimatedBuffer = fs.readFileSync(savedAnimatedPath);
  const savedAnimatedParsed = parseGIF(arrayBufferFor(savedAnimatedBuffer));
  const savedAnimatedFrames = decompressFrames(savedAnimatedParsed, true);
  if (savedAnimatedParsed.lsd.width !== 450 || savedAnimatedParsed.lsd.height !== 450 || savedAnimatedFrames.length !== 2 || JSON.stringify(savedAnimatedFrames.map((frame) => frame.delay)) !== '[80,120]') throw new Error('Saved animated crop did not preserve dimensions, frames, or timing.');
  const moreActionState = JSON.parse(await evaluate("(()=>{const card=[...document.querySelectorAll('.character-card')].find(item=>!item.classList.contains('selected'))||document.querySelector('.character-card');card.click();card.querySelector('.more-button').click();return JSON.stringify({id:card.dataset.characterId,name:card.querySelector('h3')?.textContent,active:state.activeId,selected:card.classList.contains('selected'),inspector:document.querySelector('.inspector-title h2')?.textContent,modal:document.querySelector('.modal h2')?.textContent});})()"));
  if (moreActionState.id !== moreActionState.active || !moreActionState.selected || moreActionState.inspector !== moreActionState.name || moreActionState.modal !== moreActionState.name) throw new Error(`More actions did not synchronize the selected record (${JSON.stringify(moreActionState)}).`);
  if (!(await evaluate("Boolean(document.querySelector('.modal'))"))) throw new Error('Record management modal did not open.');
  if (!(await evaluate("document.querySelector('[data-action=customize-appearance]')?.textContent.includes('Customize appearance')"))) throw new Error('Record management modal did not expose appearance customization.');
  await evaluate("document.querySelector('[data-action=customize-appearance]').click()");
  if (!(await evaluate("Boolean(document.querySelector('.appearance-modal'))"))) throw new Error('Manage Record appearance button did not open the appearance editor.');
  await evaluate("document.querySelector('[data-action=close-modal]').click()");
  await evaluate("document.querySelector('.character-card').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-context-action=copy-dna]').click()");
  if (await evaluate("Boolean(document.querySelector('.context-menu'))")) throw new Error('A non-modal context action left the context menu mounted.');
  await evaluate("document.querySelector('.character-card').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}));document.querySelector('[data-menu=file]').click()");
  if (await evaluate("Boolean(document.querySelector('.context-menu'))")) throw new Error('Opening a chrome menu left the context menu mounted.');
  await evaluate("document.querySelector('[data-action=sort-menu]').click();document.querySelector('.character-card').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:500,clientY:300}))");
  if (await evaluate("Boolean(document.querySelector('.chrome-menu')) || Boolean(document.querySelector('.sort-menu'))")) throw new Error('Opening a context menu left stale chrome or sort menus mounted.');
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  await evaluate("document.querySelector('[data-menu=file]').click()");
  if (!(await evaluate("document.querySelector('.chrome-menu')?.textContent.includes('Import collection')")) || (await evaluate("document.querySelector('.chrome-menu')?.textContent.includes('Import gallery')"))) throw new Error('File menu retained the inconsistent Import gallery label.');
  await evaluate("document.querySelector('[data-menu=file]').click()");
  await evaluate("document.querySelector('[data-menu=help]').click()");
  if (!(await evaluate("document.querySelector('.chrome-menu')?.textContent.includes('Copy selected DNA') && document.querySelector('.chrome-menu')?.textContent.includes('Ctrl+Y') && document.querySelector('.chrome-menu')?.textContent.includes('Ctrl+Click')"))) throw new Error('Help menu did not expose hotkey hints.');
  await evaluate("document.querySelector('[data-menu=help]').click()");
  await evaluate("document.querySelector('[data-menu=view]').click()");
  if (!(await evaluate("document.querySelector('[data-action=toggle-game-dock]')?.textContent.includes('CK3 game dock: On')"))) throw new Error('View menu did not expose the enabled CK3 game dock state.');
  await evaluate("(async()=>{document.querySelector('[data-action=toggle-game-dock]').click();for(let attempt=0;attempt<100&&state.gameDockPreferences.enabled;attempt+=1)await new Promise(resolve=>setTimeout(resolve,25));})()");
  if (await evaluate('state.gameDockPreferences.enabled')) throw new Error('View menu did not disable the CK3 game dock.');
  let dockPreferences = null;
  for (let attempt = 0; attempt < 100; attempt += 1) {
    try {
      dockPreferences = JSON.parse(fs.readFileSync(path.join(smokeDataDirectory, 'ui-settings.json'), 'utf8'));
      if (dockPreferences.enabled === false) break;
    } catch {}
    await delay(25);
  }
  if (dockPreferences?.enabled !== false || dockPreferences.position !== 'center') throw new Error(`Dock preferences were not persisted to the isolated archive (${JSON.stringify(dockPreferences)}).`);
  await evaluate("document.querySelector('[data-menu=view]').click()");
  const disabledDockMenu = JSON.parse(await evaluate("JSON.stringify({activeMenu:state.activeMenu,preferences:state.gameDockPreferences,label:document.querySelector('[data-action=toggle-game-dock]')?.textContent,menu:document.querySelector('.chrome-menu')?.textContent})"));
  if (!disabledDockMenu.label?.includes('CK3 game dock: Off')) throw new Error(`View menu did not reflect the disabled CK3 game dock state (${JSON.stringify(disabledDockMenu)}).`);
  await evaluate("(async()=>{document.querySelector('[data-action=toggle-game-dock]').click();for(let attempt=0;attempt<100&&!state.gameDockPreferences.enabled;attempt+=1)await new Promise(resolve=>setTimeout(resolve,25));})()");
  if (!(await evaluate('state.gameDockPreferences.enabled'))) throw new Error('View menu did not re-enable the CK3 game dock.');
  await evaluate("document.querySelector('[data-menu=help]').click();document.querySelector('[data-action=game-dock-help]').click()");
  const dockGuide = await evaluate("document.querySelector('.modal')?.textContent || ''");
  if (!dockGuide.includes('Add a character without leaving CK3') || !dockGuide.includes('Hover over it to unfold the controls') || !dockGuide.includes('Ctrl + Alt + G') || !dockGuide.includes('clipboard text only') || !dockGuide.includes('borderless') || !dockGuide.includes('Closing Bloodline closes the dock')) throw new Error('Game dock guide omitted hover, setup, privacy, hotkey, or display-mode instructions.');
  await evaluate("document.querySelector('.modal [data-action=close-modal]').click()");
  if (await evaluate('Boolean(state.modal)')) throw new Error('Game dock guide did not close.');
  await evaluate(`const input=document.querySelector('#search-input'); input.value=${JSON.stringify(firstName)}; input.dispatchEvent(new Event('input',{bubbles:true}))`);
  if ((await evaluate("document.querySelectorAll('.character-card').length")) < 1) throw new Error('Archive search did not retain the matching record.');
  await command('Emulation.setDeviceMetricsOverride', { width: 1600, height: 1150, deviceScaleFactor: 1, mobile: false });
  await delay(150);
  const heightGap = await evaluate("Math.abs(document.querySelector('.app-shell').getBoundingClientRect().bottom - window.innerHeight)");
  if (heightGap > 1.1) throw new Error(`Application shell did not stretch to the viewport (${heightGap}px gap).`);
  const footerGap = await evaluate("Math.abs(document.querySelector('.inspector-footer').getBoundingClientRect().bottom-document.querySelector('.inspector').getBoundingClientRect().bottom)");
  if (footerGap > 1.1) throw new Error(`Inspector actions were not pinned to the panel bottom (${footerGap}px gap).`);
  if ((await evaluate("getComputedStyle(document.querySelector('.main-content')).scrollbarColor")) === 'auto') throw new Error('Application scrollbars retained the browser default theme.');
  if (!(await evaluate("Boolean(document.querySelector('.window-chrome'))"))) throw new Error('Themed window chrome was not rendered.');
  await command('Emulation.setDeviceMetricsOverride', { width: 700, height: 900, deviceScaleFactor: 1, mobile: false });
  await delay(100);
  await evaluate("document.querySelector('[data-action=filters]').click()");
  const narrowFilterBounds = JSON.parse(await evaluate("(()=>{const rect=document.querySelector('#filter-panel').getBoundingClientRect();return JSON.stringify({left:rect.left,right:rect.right,width:innerWidth});})()"));
  if (narrowFilterBounds.left < 0 || narrowFilterBounds.right > narrowFilterBounds.width) throw new Error(`Filter panel escaped the narrow viewport (${narrowFilterBounds.left}-${narrowFilterBounds.right} of ${narrowFilterBounds.width}).`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  if (await evaluate("Boolean(document.querySelector('#filter-panel'))")) throw new Error('Escape did not close the filter panel.');
  await command('Emulation.setDeviceMetricsOverride', { width: 320, height: 900, deviceScaleFactor: 1, mobile: false });
  await delay(100);
  const smallDockBounds = JSON.parse(await evaluate("(()=>{const dock=document.querySelector('.command-dock').getBoundingClientRect();const living=document.querySelector('[data-action=toggle-living]').getBoundingClientRect();const search=document.querySelector('.command-search').getBoundingClientRect();const select=document.querySelector('[data-action=batch-select]').getBoundingClientRect();const card=document.querySelector('.character-card.selected .card-portrait').getBoundingClientRect();const quick=document.querySelector('.quick-sheet .inspector-portrait').getBoundingClientRect();return JSON.stringify({left:dock.left,right:dock.right,livingRight:living.right,selectRight:select.right,searchBottom:search.bottom,controlsTop:living.top,width:innerWidth,cardRatio:card.width/card.height,quickRatio:quick.width/quick.height,headingSize:parseFloat(getComputedStyle(document.querySelector('.heading-new')).fontSize),utilityWrap:getComputedStyle(document.querySelector('.utility-link')).whiteSpace})})()"));
  if (smallDockBounds.left < 0 || smallDockBounds.right > smallDockBounds.width || smallDockBounds.livingRight > smallDockBounds.width || smallDockBounds.selectRight > smallDockBounds.width || smallDockBounds.controlsTop < smallDockBounds.searchBottom) throw new Error(`The adaptive dock did not keep every command reachable at 320px (${JSON.stringify(smallDockBounds)}).`);
  if (Math.abs(smallDockBounds.cardRatio - smallDockBounds.quickRatio) > .01 || smallDockBounds.headingSize !== 0 || smallDockBounds.utilityWrap !== 'nowrap') throw new Error(`Mobile typography overrode icon-only or portrait framing rules (${JSON.stringify(smallDockBounds)}).`);
  await evaluate("document.querySelector('[data-action=filters]').click()");
  const smallFilterBounds = JSON.parse(await evaluate("(()=>{const rect=document.querySelector('#filter-panel').getBoundingClientRect();return JSON.stringify({left:rect.left,right:rect.right,width:innerWidth})})()"));
  if (smallFilterBounds.left < 0 || smallFilterBounds.right > smallFilterBounds.width) throw new Error(`The small-screen filter popover escaped the viewport (${JSON.stringify(smallFilterBounds)}).`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))");
  await command('Emulation.setDeviceMetricsOverride', { width: 1600, height: 1150, deviceScaleFactor: 1, mobile: false });
  const renderBenchmark = JSON.parse(await evaluate(`(async()=>{
    const gallery=getGallery();
    const original={characters:gallery.characters,query:state.query,filters:state.filters,view:state.view,sort:state.sort,activeId:state.activeId,focusContext:state.focusContext,selectedVariantIndex:state.selectedVariantIndex,visibleLimit:state.visibleLimit};
    const characters=Array.from({length:750},(_,index)=>({id:\`benchmark-\${index}\`,name:\`Benchmark Character \${index}\`,title:'',images:[],dna:'',note:'',tags:[],created:index,modified:index,coverIndex:0,variants:0}));
    characters.forEach((character)=>state.imageUrls.set(character.id,[]));
    gallery.characters=characters;state.query='';state.filters={dna:'all',favorites:false,tags:new Set()};state.view='cards';state.sort='custom';state.activeId='benchmark-1';state.focusContext='character';state.selectedVariantIndex=null;state.visibleLimit=750;
    const start=performance.now();render();const duration=performance.now()-start;
    const count=document.querySelectorAll('.character-card').length;
    const originalFullMorph=morphAppContent;let scopedFullMorphs=0;morphAppContent=(...args)=>{scopedFullMorphs+=1;return originalFullMorph(...args);};
    state.activeMenu='help';render('chrome');state.contextMenu={type:'character',id:'benchmark-0',x:8,y:8};render('context');state.contextMenu=null;state.activeMenu=null;render('context');
    const retainedCard=document.querySelector('[data-character-id="benchmark-749"]');
    const selectionStart=performance.now();document.querySelector('[data-character-id="benchmark-0"]').click();const selectionDuration=performance.now()-selectionStart;
    const retained=retainedCard===document.querySelector('[data-character-id="benchmark-749"]');
    const modalStart=performance.now();showCharacterModal();const modalDuration=performance.now()-modalStart;
    const retainedDuringModal=retainedCard===document.querySelector('[data-character-id="benchmark-749"]');
    state.modal=null;render('modal');
    morphAppContent=originalFullMorph;
    gallery.characters=original.characters;state.query=original.query;state.filters=original.filters;state.view=original.view;state.sort=original.sort;state.activeId=original.activeId;state.focusContext=original.focusContext;state.selectedVariantIndex=original.selectedVariantIndex;state.visibleLimit=original.visibleLimit;
    characters.forEach((character)=>state.imageUrls.delete(character.id));render();
    return JSON.stringify({count,duration:Math.round(duration),selectionDuration:Math.round(selectionDuration),modalDuration:Math.round(modalDuration),retained,retainedDuringModal,scopedFullMorphs});
  })()`));
  if (renderBenchmark.count !== 750) throw new Error(`Large archive render omitted records (${renderBenchmark.count} of 750).`);
  if (renderBenchmark.duration > 1000) throw new Error(`Large archive render exceeded the regression ceiling (${renderBenchmark.duration}ms).`);
  if (!renderBenchmark.retained) throw new Error('Large archive selection replaced an unrelated keyed character card.');
  if (renderBenchmark.selectionDuration > 1000) throw new Error(`Large archive selection update exceeded the regression ceiling (${renderBenchmark.selectionDuration}ms).`);
  if (!renderBenchmark.retainedDuringModal) throw new Error('Large archive modal update replaced an unrelated keyed character card.');
  if (renderBenchmark.modalDuration > 1000) throw new Error(`Large archive modal update exceeded the regression ceiling (${renderBenchmark.modalDuration}ms).`);
  if (renderBenchmark.scopedFullMorphs !== 0) throw new Error(`Scoped updates invoked the full application morph ${renderBenchmark.scopedFullMorphs} time(s).`);
  if (!(await evaluate("(async()=>{const prior=state.modal;let resolve;const pending=runPortraitSourceRequest(()=>new Promise(done=>{resolve=done}));state.modal='<div class=modal-backdrop></div>';await Promise.resolve();resolve({sourceId:'stale-source'});const result=await pending;const preserved=state.modal==='<div class=modal-backdrop></div>';state.modal=prior;render('modal');return result===undefined&&preserved})()"))) throw new Error('A stale portrait request replaced a newer modal workflow.');
  const portraitLoading = JSON.parse(await evaluate(`(async()=>{
    const originalRender=render;const originalVisibleCharacters=visibleCharacters;const originalPromiseAll=Promise.all;
    let pathBatches=0;let filterPasses=0;let finishDeleted;let delayNextSingle=false;
    try{
      const characters=Array.from({length:96},(_,index)=>({id:\`url-\${index}\`,name:\`URL Character \${index}\`,title:'',images:[\`portrait-\${index}.png\`],dna:'',note:'',tags:[],created:index,modified:index,coverIndex:0}));
      state.galleries=[{name:'URL Loading Archive',characters}];state.activeGallery='URL Loading Archive';state.allGalleries=false;
      state.query='';state.filters={dna:'all',favorites:false,tags:new Set()};state.sort='custom';state.view='cards';state.visibleLimit=48;
      state.activeId=null;state.focusContext='collection';state.selectedVariantIndex=null;state.comparisonIds=[];state.comparisonExpanded=false;state.modal=null;state.imageUrls=new Map();
      render=()=>{};
      Promise.all=function(values){const input=Array.from(values);if(input.length===1){pathBatches+=1;if(delayNextSingle){delayNextSingle=false;return new Promise((resolve,reject)=>{finishDeleted=()=>originalPromiseAll.call(Promise,input).then(resolve,reject);});}}return originalPromiseAll.call(Promise,input);};
      const first=updateImageUrls(characters);const duplicate=updateImageUrls(characters);await originalPromiseAll.call(Promise,[first,duplicate]);
      const initial={pathBatches,cached:state.imageUrls.size};
      state.visibleLimit=96;await updateImageUrls(characters);const expanded=state.imageUrls.size;
      characters[0].images=['replacement.png'];await updateImageUrls(characters);const replacement=state.imageUrls.get('url-0')?.[0]||'';
      state.visibleLimit=48;state.activeId='url-95';state.focusContext='character';state.imageUrls=new Map();await updateImageUrls(characters);
      const quickLook={cached:state.imageUrls.size,active:state.imageUrls.has('url-95')};
      await new Promise(resolve=>setTimeout(resolve,0));render=originalRender;
      visibleCharacters=function(...args){filterPasses+=1;return originalVisibleCharacters.apply(this,args);};
      render();const fullRenderPasses=filterPasses;
      render=()=>{};state.activeId=null;state.focusContext='collection';state.imageUrls=new Map();
      state.galleries.push({name:'Outside Comparison',characters:[{id:'outside-view',name:'Outside View',images:['outside.png'],dna:'',tags:[],created:1,modified:1}]});
      state.comparisonIds=['outside-view'];await updateImageUrls(characters);
      const comparison=state.imageUrls.get('outside-view')?.[0]||'';
      state.galleries[1].characters.push({id:'deleted-inflight',name:'Deleted In Flight',images:['deleting.png'],dna:'',tags:[],created:2,modified:2});
      state.comparisonIds=['deleted-inflight'];delayNextSingle=true;const outstanding=updateImageUrls(characters);
      state.galleries[1].characters=state.galleries[1].characters.filter(character=>character.id!=='deleted-inflight');state.comparisonIds=[];
      finishDeleted();await outstanding;
      const deletedDropped=!state.imageUrls.has('deleted-inflight');
      return JSON.stringify({initial,expanded,replacement,quickLook,fullRenderPasses,comparison,deletedDropped});
    }finally{render=originalRender;visibleCharacters=originalVisibleCharacters;Promise.all=originalPromiseAll;}
  })()`));
  if (portraitLoading.initial.pathBatches !== 48 || portraitLoading.initial.cached !== 48) throw new Error(`Portrait loading exceeded the render window or duplicated in-flight requests (${JSON.stringify(portraitLoading)}).`);
  if (portraitLoading.expanded !== 96) throw new Error(`Portrait loading did not follow the expanded render window (${JSON.stringify(portraitLoading)}).`);
  if (!portraitLoading.replacement.endsWith('/replacement.png')) throw new Error(`Same-length portrait replacement retained a stale URL (${JSON.stringify(portraitLoading)}).`);
  if (portraitLoading.quickLook.cached !== 49 || !portraitLoading.quickLook.active) throw new Error(`Off-screen Quick Look did not retain its required portrait URL (${JSON.stringify(portraitLoading)}).`);
  if (portraitLoading.fullRenderPasses !== 1) throw new Error(`Quick Look repeated the full filter-and-sort pass (${portraitLoading.fullRenderPasses} passes).`);
  if (!portraitLoading.comparison.endsWith('/outside.png')) throw new Error(`A comparison portrait outside the current collection was dropped (${JSON.stringify(portraitLoading)}).`);
  if (!portraitLoading.deletedDropped) throw new Error('A deleted character’s late portrait URL was inserted after deletion.');
  console.log(`Renderer smoke test passed: archive, combinable filters, animated sorting, Ctrl-click selection, list portrait previews, stable selection scrolling, custom ordering, favorites, variants, character appearance, clipboard DNA and DNA-only creation, DNA undo/redo, static and animated GIF cropping, themed scrollbars, clipboard creation, batch deletion, collection context menus and ordering, focused deletion, inspector, notes, menus, shortcuts, search, resizing, a 750-record render in ${renderBenchmark.duration}ms, a scoped selection update in ${renderBenchmark.selectionDuration}ms, and a scoped modal update in ${renderBenchmark.modalDuration}ms.`);
  socket.close();
  await cleanup();
}

main().catch((error) => { console.error(error); process.exitCode = 1; return cleanup(); });
