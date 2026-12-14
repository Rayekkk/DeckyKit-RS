import { ReactNode } from "react";
export type Tab<Id extends string = string> = {
    id: Id;
    title: string;
    icon: ReactNode;
};
export declare function BumperTabs<Id extends string>({ tabs, active, onSelect, children }: {
    tabs: Tab<Id>[];
    active: string;
    onSelect(id: Id): void;
    children: ReactNode;
}): import("react").JSX.Element;
