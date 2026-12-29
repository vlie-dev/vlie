//! tests: K06004 java-property-pairs-with-open-nullness
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8673663b1e7241f2
// ===== file: org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.TYPE_USE})
public @interface NotNull {}
// ===== file: org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.TYPE_USE})
public @interface Nullable {}
// ===== file: p/Beans.java =====
package p;

import java.util.List;
import org.jetbrains.annotations.NotNull;
import org.jetbrains.annotations.Nullable;

// A type that states no nullness pairs with either, at any depth.
public class Beans {
    public static class SetterStates {
        public String getName() { return ""; }
        public void setName(@NotNull String n) {}
    }
    public static class GetterStates {
        @NotNull public String getName() { return ""; }
        public void setName(String n) {}
    }
    public static class BothNullable {
        @Nullable public String getName() { return null; }
        public void setName(@Nullable String n) {}
    }
    public static class Unboxed {
        @NotNull public Integer getName() { return 1; }
        public void setName(int n) {}
    }
    public static class InArgument {
        public List<@NotNull String> getName() { return null; }
        public void setName(List<String> n) {}
    }
    // A supertype pairs the accessors, and the setter takes what the getter
    // returns.
    public static class Base {
        public String getName() { return ""; }
        public void setName(String n) {}
    }
    public static class NarrowedGetter extends Base {
        @Override @NotNull public String getName() { return ""; }
    }
    public static class WidenedSetter extends Base {
        @Override @NotNull public String getName() { return ""; }
        @Override public void setName(@Nullable String n) {}
    }
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

fun assign(
    a: SetterStates,
    b: GetterStates,
    c: BothNullable,
    d: Unboxed,
    e: InArgument,
    f: NarrowedGetter,
    g: WidenedSetter,
) {
    a.name = "y"
    b.name += "y"
    c.name = null
    d.name++
    e.name = listOf("y")
    f.name = f.name + "y"
    g.name = "y"
}
