import type { ClassField, ClassName, ClassView } from "../protocol";

export const sameClass = (a: ClassName, b: ClassName) =>
  a.file === b.file && a.name === b.name && a.generics === b.generics;

/** The namespace, and the name as C# writes it. A class inside another keeps that one's name. */
export function parts({ name, generics }: ClassName) {
  const dot = name.lastIndexOf(".");
  const made = generics ? `<${",".repeat(generics - 1)}>` : "";
  return { space: dot < 0 ? "" : name.slice(0, dot), short: name.slice(dot + 1) + made };
}

/** Of `Player.Update`, as `ClassUse` writes it: the member. */
export function memberIn(text: string) {
  const made = [".cctor", ".ctor"].find((name) => text.endsWith(name));
  return made ?? text.slice(text.lastIndexOf(".") + 1);
}

/** What is chosen in a class. `id` is the number of a method, as several can have one name. */
export interface Member {
  kind: "field" | "property" | "method";
  name: string;
  /** Of a field that a parent has. */
  of?: string;
  id?: number;
}

/** To choose by name alone, as a search or a link does. */
export function memberNamed(view: ClassView, name: string): Member | null {
  const plain = name.replace(/\(\)$/, "");
  const field = view.fields.find((f) => f.name === plain);
  const method = view.methods.find((m) => m.name === plain);
  if (method && (name.endsWith("()") || !field)) {
    return { kind: "method", name: plain, id: method.id };
  }
  if (field) return fieldMember(field);
  const property = view.properties.find((p) => p.name === plain);
  return property ? { kind: "property", name: plain } : null;
}

export const fieldMember = (field: ClassField): Member => ({
  kind: "field",
  name: field.name,
  of: field.of,
});
