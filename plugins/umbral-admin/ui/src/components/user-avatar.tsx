import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import type { Avatar as AvatarInfo } from "@/lib/api-types";
import { cn } from "@/lib/utils";

/** The user's picture when the app configured one, else their monogram. */
export function UserAvatar({ avatar, className }: { avatar: AvatarInfo; className?: string }) {
  return (
    <Avatar className={cn("size-8", className)}>
      {avatar.url && <AvatarImage src={avatar.url} alt="" />}
      <AvatarFallback className="text-xs font-medium">{avatar.monogram}</AvatarFallback>
    </Avatar>
  );
}
