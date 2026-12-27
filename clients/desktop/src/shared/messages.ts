// Why a post was left out, by the name that the engine gives.
const SKIPS: Record<string, string> = {
  navigation_failed: '포스트가 열리지 않았습니다',
  publication_unavailable: '지워졌거나 볼 수 없는 포스트입니다',
  media_unavailable: '사진을 찾지 못했습니다',
  carousel_incomplete: '여러 장 중 일부를 넘겨 보지 못했습니다',
  download_failed: '사진을 내려받지 못했습니다',
  analysis_failed: '사람이 있는지 확인하지 못했습니다',
  membership_unverified: '이 프로필의 포스트인지 확인하지 못했습니다',
  membership_unavailable: '이 프로필의 포스트인지 볼 수 없었습니다',
};
export const skipOf = (reason: string) => SKIPS[reason] ?? '읽지 못했습니다';
