const assert = require('node:assert/strict');
const {
  captureAreaInVideo,
  captureCropFromArea,
  captureCropInArea,
  centeredCaptureCrop,
  defaultCaptureCrop,
  displayRectForVideo,
  dragCaptureCrop,
  moveCaptureCrop,
  normalizedCaptureCrop,
  resizeCaptureCrop,
  resizeCaptureCropFromCenter,
  restoredCaptureCrop,
  selectionRectForCrop,
  snapCaptureCrop,
} = require('../renderer/capture-geometry.js');

function main() {
  assert.deepEqual(displayRectForVideo(640, 360, 1920, 1080), { x: 0, y: 0, width: 640, height: 360 });
  assert.deepEqual(displayRectForVideo(640, 360, 2560, 1080), { x: 0, y: 45, width: 640, height: 270 });
  assert.deepEqual(displayRectForVideo(640, 360, 1080, 1920), { x: 218.75, y: 0, width: 202.5, height: 360 });
  assert.deepEqual(defaultCaptureCrop(2560, 1080), { x: 740, y: 0, size: 1080 });

  const wideDisplay = displayRectForVideo(640, 360, 2560, 1080);
  const crop = dragCaptureCrop({ x: 160, y: 90 }, { x: 430, y: 270 }, wideDisplay, 2560, 1080);
  assert.deepEqual(crop, { x: 640, y: 360, size: 720 });
  assert.deepEqual(selectionRectForCrop(crop, wideDisplay, 2560, 1080), { x: 160, y: 135, size: 180 });

  const tallDisplay = displayRectForVideo(640, 360, 1080, 1920);
  const tallCrop = dragCaptureCrop({ x: 10, y: 10 }, { x: 170, y: 300 }, tallDisplay, 1080, 1920);
  assert.deepEqual(tallCrop, { x: 53, y: 53, size: 853 });
  const tallSelection = selectionRectForCrop(tallCrop, tallDisplay, 1080, 1920);
  assert.ok(Math.abs(tallSelection.x - 228.6875) < 0.001);
  assert.ok(Math.abs(tallSelection.y - 9.9375) < 0.001);
  assert.ok(Math.abs(tallSelection.size - 159.9375) < 0.001);

  assert.deepEqual(moveCaptureCrop({ x: 100, y: 80, size: 300 }, 75, -120, 1920, 1080), { x: 175, y: 0, size: 300 });
  assert.deepEqual(moveCaptureCrop({ x: 1700, y: 900, size: 300 }, 50, 50, 1920, 1080), { x: 1620, y: 780, size: 300 });

  const resizeCases = [
    ['north-west', { x: 40, y: 80 }, { x: 40, y: 40, size: 360 }],
    ['north-east', { x: 460, y: 70 }, { x: 100, y: 40, size: 360 }],
    ['south-east', { x: 470, y: 440 }, { x: 100, y: 100, size: 370 }],
    ['south-west', { x: 30, y: 450 }, { x: 30, y: 100, size: 370 }],
  ];
  resizeCases.forEach(([handle, point, expected]) => {
    assert.deepEqual(resizeCaptureCrop({ x: 100, y: 100, size: 300 }, handle, point, 1920, 1080, 48), expected);
  });
  assert.deepEqual(resizeCaptureCrop({ x: 100, y: 100, size: 300 }, 'north-west', { x: 390, y: 390 }, 1920, 1080, 48), { x: 352, y: 352, size: 48 });

  assert.deepEqual(resizeCaptureCropFromCenter({ x: 100, y: 100, size: 300 }, 100, 1920, 1080, 48), { x: 50, y: 50, size: 400 });
  assert.deepEqual(resizeCaptureCropFromCenter({ x: 10, y: 10, size: 100 }, -200, 1920, 1080, 48), { x: 36, y: 36, size: 48 });
  assert.deepEqual(centeredCaptureCrop({ x: 1200, y: 250, size: 500 }, 1920, 1080), { x: 710, y: 290, size: 500 });

  assert.deepEqual(snapCaptureCrop({ x: 705, y: 6, size: 500 }, 1920, 1080, 8), { x: 710, y: 0, size: 500 });
  assert.deepEqual(snapCaptureCrop({ x: 698, y: 20, size: 500 }, 1920, 1080, 8), { x: 698, y: 20, size: 500 });

  const normalized = normalizedCaptureCrop({ x: 1200, y: 270, size: 540 }, 1920, 1080);
  assert.deepEqual(normalized, { centerX: 0.765625, centerY: 0.5, size: 0.5 });
  assert.deepEqual(restoredCaptureCrop(normalized, 2560, 1440), { x: 1600, y: 360, size: 720 });
  assert.equal(restoredCaptureCrop({ centerX: 'bad', centerY: 0.5, size: 0.5 }, 1920, 1080), null);

  /* A 1600x900 game in a window with a 31 px title bar and 1 px borders. */
  const windowed = { x: 1, y: 31, width: 1600, height: 900, frameWidth: 1602, frameHeight: 932 };
  const gameArea = captureAreaInVideo(windowed, 1602, 932);
  assert.deepEqual(gameArea, { x: 1, y: 31, width: 1600, height: 900 });
  assert.deepEqual(captureAreaInVideo(windowed, 1068, 620), { x: 1, y: 21, width: 1066, height: 598 }, 'The same window fits a video that was scaled down.');
  /* The same window can be recorded without its title bar. Cutting one off again would move
     and shrink the portrait. */
  assert.deepEqual(captureAreaInVideo(windowed, 1600, 900), { x: 0, y: 0, width: 1600, height: 900 }, 'A video that shows only the game picture is used completely.');
  assert.deepEqual(captureAreaInVideo(windowed, 1066, 600), { x: 0, y: 0, width: 1066, height: 600 }, 'Scaling does not change which of the two it is.');
  /* Both sizes were measured for one real 900x660 window. */
  const measured = { x: 1, y: 31, width: 884, height: 621, frameWidth: 886, frameHeight: 653 };
  assert.deepEqual(captureAreaInVideo(measured, 886, 652), { x: 1, y: 31, width: 884, height: 620 });
  assert.deepEqual(captureAreaInVideo(measured, 884, 620), { x: 0, y: 0, width: 884, height: 620 });
  /* On a 4K display the title bar changes the proportions least. */
  const maximized = { x: 0, y: 31, width: 3840, height: 2081, frameWidth: 3840, frameHeight: 2112 };
  assert.deepEqual(captureAreaInVideo(maximized, 3840, 2112), { x: 0, y: 31, width: 3840, height: 2081 });
  assert.deepEqual(captureAreaInVideo(maximized, 3840, 2080), { x: 0, y: 0, width: 3840, height: 2080 });
  assert.deepEqual(captureAreaInVideo({ x: 0, y: 0, width: 2560, height: 1440, frameWidth: 2560, frameHeight: 1440 }, 2560, 1440), { x: 0, y: 0, width: 2560, height: 1440 }, 'A borderless game fills its window.');
  assert.deepEqual(captureAreaInVideo(null, 1600, 900), { x: 0, y: 0, width: 1600, height: 900 }, 'Without a known game area the whole video can be framed.');
  assert.deepEqual(captureCropFromArea({ x: 400, y: 200, size: 300 }, gameArea), { x: 401, y: 231, size: 300 });
  assert.deepEqual(captureCropInArea({ x: 401, y: 231, size: 300 }, gameArea), { x: 400, y: 200, size: 300 });

  console.log('Capture geometry test passed: letterboxing, drawing, moving, resizing, snapping, persistence, bounds, game area, and selection alignment.');
}

main();
