import { elevationPoints } from "./profile";
import "./theme.css";

type Props = {
  name: string;
  profile: number[];
};

export function TrailMap({ name, profile }: Props) {
  return (
    <svg viewBox="0 0 300 100" role="img" aria-label={name}>
      <polyline
        points={elevationPoints(profile)}
        fill="none"
        stroke="currentColor"
        strokeWidth={2}
        strokeLinejoin="round"
      />
    </svg>
  );
}
