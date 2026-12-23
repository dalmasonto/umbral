import { Link } from "react-router";
import { NotFoundState } from "@/components/states";
import { paths } from "@/lib/links";

export function NotFoundPage() {
  return (
    <div className="mx-auto max-w-lg space-y-4 p-6">
      <NotFoundState message="There is nothing at this address." />
      <p className="text-center text-sm">
        <Link to={paths.home} className="text-primary underline-offset-4 hover:underline">
          Back to the overview
        </Link>
      </p>
    </div>
  );
}
