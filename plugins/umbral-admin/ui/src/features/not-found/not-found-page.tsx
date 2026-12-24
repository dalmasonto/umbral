import { usePageName } from "@/app/page-name";
import { NotFoundState } from "@/components/states";
import { TextLink } from "@/components/entity-link";
import { paths } from "@/lib/links";

/**
 * The one screen for an address that holds nothing: a path no route has, a model or a view that does not exist. It says it in
 * the admin's own words (never the API's, which carry the table's name in backticks) and tells the shell, so the breadcrumb
 * and the tab say "Not found" rather than the raw name in the URL.
 */
export function NotFoundPage() {
  usePageName({ notFound: true });
  return (
    <div className="mx-auto max-w-lg space-y-4">
      <NotFoundState heading message="There is nothing at this address." />
      <p className="text-center text-sm">
        <TextLink to={paths.home}>Back to the dashboard</TextLink>
      </p>
    </div>
  );
}
