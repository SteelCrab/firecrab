import { CircleAlert } from "lucide-react";
import type { VmResponse } from "../../bindings";
import { useI18n } from "../../i18n";

type Notices<Value extends string | undefined> = Partial<
  Record<NonNullable<Value>, [string, string]>
>;

const LAST_STOP: Notices<VmResponse["lastStop"]> = {
  forced: [
    "The last stop was forced. Files written just before it may be lost.",
    "마지막 정지가 강제로 끝났습니다. 직전에 쓴 파일이 없을 수 있습니다.",
  ],
};

const PREVIOUS_SHUTDOWN: Notices<VmResponse["previousShutdown"]> = {
  unclean: [
    "The previous shutdown was not clean. Check recently written files.",
    "앞선 종료가 정상이 아니었습니다. 최근에 쓴 파일을 확인하세요.",
  ],
};

const NETWORK_WARNING: Notices<VmResponse["networkWarning"]> = {
  dnsUnreachable: [
    "No internet: the VM could not resolve DNS names when it started.",
    "인터넷 없음: VM이 켜질 때 이름을 찾지 못했습니다.",
  ],
};

/**
 * What a person should know about the VM's last stop and latest start. A value
 * without a text here, such as one from a newer API, shows nothing.
 */
export default function VmNotices({ vm }: { vm: VmResponse }) {
  const { t } = useI18n();
  const notices = [
    vm.lastStop && LAST_STOP[vm.lastStop],
    vm.previousShutdown && PREVIOUS_SHUTDOWN[vm.previousShutdown],
    vm.networkWarning && NETWORK_WARNING[vm.networkWarning],
  ].filter((notice) => notice != null);

  // Always rendered: screen readers skip a live region that appears with its text.
  return (
    <div role="status">
      {notices.map((notice) => (
        <div key={notice[0]} className="alert warn vm-notice">
          <CircleAlert aria-hidden="true" />
          <span>{t(...notice)}</span>
        </div>
      ))}
    </div>
  );
}
