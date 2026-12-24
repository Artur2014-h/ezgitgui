import type { HistoryGraphRow } from './historyModel';
import {
  GRAPH_LANE_PADDING,
  GRAPH_LANE_WIDTH,
} from './historyModel';

const ROW_HEIGHT = 48;
const NODE_RADIUS = 5;
const LANE_COLORS = [
  '#2563eb',
  '#15803d',
  '#b45309',
  '#7c3aed',
  '#b42318',
  '#0e7490',
];

function laneColor(lane: number): string {
  return LANE_COLORS[lane % LANE_COLORS.length] ?? LANE_COLORS[0]!;
}

function laneCenter(lane: number): number {
  return (
    GRAPH_LANE_PADDING +
    lane * GRAPH_LANE_WIDTH +
    GRAPH_LANE_WIDTH / 2
  );
}

export interface CommitGraphCellProps {
  row: HistoryGraphRow;
  width: number;
}

/**
 * Custom SVG lane renderer for a single commit row. The lane layout is
 * computed in TypeScript from loaded commit metadata; no external graph
 * library is used.
 */
export function CommitGraphCell({ row, width }: CommitGraphCellProps) {
  const centerY = ROW_HEIGHT / 2;
  const nodeX = laneCenter(row.nodeLane);
  return (
    <svg
      className="history-graph-cell"
      width={width}
      height={ROW_HEIGHT}
      viewBox={`0 0 ${width} ${ROW_HEIGHT}`}
      aria-hidden="true"
      focusable="false"
      data-testid="history-graph-cell"
      data-oid={row.oid}
      data-lanes={row.laneCount}
    >
      {row.before.map((oid, lane) =>
        oid ? (
          <line
            key={`in-${lane}`}
            x1={laneCenter(lane)}
            y1={0}
            x2={laneCenter(lane)}
            y2={centerY}
            stroke={laneColor(lane)}
            strokeWidth={2}
          />
        ) : null,
      )}
      {row.after.map((oid, lane) =>
        oid ? (
          <line
            key={`out-${lane}`}
            x1={laneCenter(lane)}
            y1={centerY}
            x2={laneCenter(lane)}
            y2={ROW_HEIGHT}
            stroke={laneColor(lane)}
            strokeWidth={2}
          />
        ) : null,
      )}
      {row.parentEdges.map((edge, index) => (
        <path
          key={`edge-${edge.oid}-${index}`}
          d={`M ${nodeX} ${centerY} C ${nodeX} ${
            centerY + ROW_HEIGHT / 4
          }, ${laneCenter(edge.lane)} ${centerY + ROW_HEIGHT / 4}, ${laneCenter(
            edge.lane,
          )} ${ROW_HEIGHT}`}
          fill="none"
          stroke={laneColor(edge.lane)}
          strokeWidth={2}
        />
      ))}
      <circle
        cx={nodeX}
        cy={centerY}
        r={NODE_RADIUS}
        fill={laneColor(row.nodeLane)}
        stroke="var(--color-surface)"
        strokeWidth={1.5}
      />
    </svg>
  );
}
