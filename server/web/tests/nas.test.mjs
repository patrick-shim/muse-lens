// The check of the NAS in a real browser against the stand-in server, from the committed dist/.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, prepare = () => {}) {
  const server = await serve();
  prepare(server.state.nas);
  const page = await browser.newPage({ locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(async () => {
    await page.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(`${server.url}/app/cleanup?view=nas`);
  await page.getByRole('heading', { name: 'NAS 확인' }).waitFor();
  const asked = () => server.state.changes.map(({ path, method: _, request_id: __, ...body }) => [path.split('/').pop(), body]);
  return { page, nas: server.state.nas, asked };
}
const button = (page, name) => page.getByRole('button', { name, exact: true });

test('files that are gone are asked about, with their names, before anything is recorded', async (t) => {
  const { page, asked } = await open(t);
  await page.getByText('사진 240장이 사라졌습니다. 직접 지우셨나요?').waitFor();
  await button(page, '목록 보고 답하기').click();
  const question = page.getByRole('dialog');
  await question.getByText('데모 유나/demo_20_01.jpg').waitFor();
  await question.getByText('이 밖에 238장이 더 있습니다.').waitFor();
  assert.deepEqual(asked(), []);
  await question.getByRole('button', { name: '아니요, 그대로 두기' }).click();
  await page.getByText('사진 240장이 아직 제자리에 없습니다').waitFor();
  await button(page, '다시 답하기').click();
  await question.getByRole('button', { name: '네, 제가 지웠습니다' }).click();
  await page.getByText('아직 제자리에 없습니다').waitFor({ state: 'hidden' });
  const until = '2026-01-02T03:04:05Z';
  assert.deepEqual(asked(), [['answer', { until, yes: false }], ['answer', { until, yes: true }]]);
});

test('an answer to a question that changed is not taken', async (t) => {
  const { page, nas } = await open(t);
  await button(page, '목록 보고 답하기').click();
  nas.facts.question = { ...nas.facts.question, until: '2026-01-02T04:04:05Z', files: 241 };
  await button(page, '네, 제가 지웠습니다').click();
  await page.getByText('그사이 사라진 사진의 목록이 바뀌었습니다').waitFor();
  await page.getByText('사진 241장이 사라졌습니다').waitFor();
});

test('a preview changes nothing and says so, and the check after it takes its place', async (t) => {
  const { page, asked } = await open(t, (nas) => {
    delete nas.facts.last;
    delete nas.facts.question;
  });
  await page.getByText('아직 확인한 적이 없습니다').waitFor();
  await button(page, '미리 보기').click();
  await page.getByText('새로 생기거나 바뀐 사진을 읽고 있습니다').waitFor();
  await page.getByText('아직 아무것도 바꾸지 않았습니다').waitFor();
  await page.getByText('더할 사진').waitFor();
  // What the owner has to do about each thing that was found.
  await page.getByText('백업에 있으면 그 파일로').waitFor();
  await page.getByRole('link', { name: '프로필에서 저장 폴더 바꾸기' }).waitFor();
  await button(page, '지금 확인').click();
  await page.getByRole('heading', { name: '마지막 결과' }).waitFor();
  assert.equal(await page.getByText('더할 사진').count(), 0);
  assert.deepEqual(asked(), [['run', { kind: 'preview' }], ['run', { kind: 'quick' }]]);
});

test('a check that did not work says why and that nothing changed', async (t) => {
  const { page } = await open(t, (nas) => (nas.fails = 'archive_unavailable'));
  await button(page, '모든 사진 다시 읽기').click();
  await page.getByText('확인하지 못해 기록을 그대로 두었습니다').waitFor();
});

test('the times are set only when the schedule is on', async (t) => {
  const { page, asked } = await open(t);
  assert.equal(await page.getByRole('radiogroup', { name: '달라진 것을 얼마마다 찾을지' }).count(), 0);
  await page.getByRole('switch', { name: '정한 시각에 확인' }).click();
  await page.getByRole('radio', { name: '6시간' }).click();
  await page.getByRole('radio', { name: '6시간', checked: true }).waitFor();
  const time = page.getByLabel('모든 사진을 다시 읽기 시작할 시각');
  assert.equal(await time.inputValue(), '03:00');
  await time.fill('04:30');
  const kept = page.waitForResponse((response) => response.request().method() !== 'GET');
  await time.blur();
  await kept;
  assert.deepEqual(asked().map(([, body]) => body.schedule), [
    { on: true, every_hours: 1, full_at: 180 },
    { on: true, every_hours: 6, full_at: 180 },
    { on: true, every_hours: 6, full_at: 270 },
  ]);
});
