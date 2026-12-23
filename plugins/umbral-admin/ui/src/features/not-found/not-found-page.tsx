import { NotFoundState } from "@/components/states";
import { TextLink } from "@/components/entity-link";
import { paths } from "@/lib/links";

export function NotFoundPage() {
  return (
    <div className="mx-auto max-w-lg space-y-4">
      <NotFoundState message="There is nothing at this address." />
      <p className="text-center text-sm">
        <TextLink to={paths.home}>
          Back to the dashboard
        </TextLink>
      </p>
    </div>
  );
}
