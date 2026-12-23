import Chart from "react-apexcharts";
import "apexcharts/dist/apexcharts.css";
import type { ChartConfig } from "@/features/widgets/chart-options";

/**
 * The one place ApexCharts is imported, so the library (large) and its stylesheet land in a chunk that is only
 * downloaded when a tile has a chart to draw. Everything else describes the chart as data (`ChartConfig`).
 */
export default function ApexChart({ config, height }: { config: ChartConfig; height: number }) {
  return <Chart type={config.type} series={config.series} options={config.options} height={height} width="100%" />;
}
