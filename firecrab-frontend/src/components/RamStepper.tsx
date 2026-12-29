import { isValidRam, stepRamValue } from "../model";
import { useI18n } from "../i18n";

interface RamStepperProps {
  id: string;
  value: string;
  onChange: (value: string) => void;
}

export default function RamStepper({ id, value, onChange }: RamStepperProps) {
  const { t } = useI18n();
  const step = (direction: 1 | -1) => {
    onChange(String(stepRamValue(Number(value) || 0, direction)));
  };

  return (
    <div className="ram-stepper">
      <input
        id={id}
        className="ram-stepper-value"
        value={value}
        aria-invalid={!isValidRam(Number(value))}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            step(event.key === "ArrowUp" ? 1 : -1);
          }
        }}
        inputMode="numeric"
      />
      <div className="ram-stepper-buttons">
        <button
          type="button"
          className="ram-stepper-btn"
          onClick={() => step(1)}
          aria-label={t("Increase RAM", "RAM 증가")}
        >
          ▲
        </button>
        <button
          type="button"
          className="ram-stepper-btn"
          onClick={() => step(-1)}
          aria-label={t("Decrease RAM", "RAM 감소")}
        >
          ▼
        </button>
      </div>
    </div>
  );
}
