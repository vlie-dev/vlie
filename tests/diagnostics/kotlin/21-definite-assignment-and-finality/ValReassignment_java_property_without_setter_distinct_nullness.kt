//! verdict: kotlinc 2.4.20 reject h=f5ffc102781f1c45 VAL_REASSIGNMENT@69:7 VAL_REASSIGNMENT@71:7 VAL_REASSIGNMENT@72:7 VAL_REASSIGNMENT@76:7 VAL_REASSIGNMENT@77:7 VAL_REASSIGNMENT@78:7 VAL_REASSIGNMENT@82:7 VAL_REASSIGNMENT@83:7 VAL_REASSIGNMENT@84:7 VAL_REASSIGNMENT@85:7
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

public class Beans {
    public static class NullableSetter {
        @NotNull public String getName() { return ""; }
        public void setName(@Nullable String n) {}
    }
    public static class NullableGetter {
        @Nullable public String getName() { return null; }
        public void setName(@NotNull String n) {}
    }
    public static class Boxed {
        public int getName() { return 1; }
        public void setName(@Nullable Integer n) {}
    }
    public static class Unboxed {
        @Nullable public Integer getName() { return 1; }
        public void setName(int n) {}
    }
    public static class InArgument {
        public List<@Nullable String> getName() { return null; }
        public void setName(List<@NotNull String> n) {}
    }
    public static class Generic<T> {
        @NotNull public T getName() { return null; }
        public void setName(@Nullable T n) {}
    }
    public static class Holder<T> { @NotNull public T getName() { return null; } }
    public static class Substituted extends Holder<String> {
        public void setName(@Nullable String n) {}
    }
    // The supertype pairs its accessors, but this setter doesn't take what
    // this getter returns.
    public static class Base {
        public String getName() { return ""; }
        public void setName(String n) {}
    }
    public static class NarrowedSetter extends Base {
        @Override @Nullable public String getName() { return null; }
        @Override public void setName(@NotNull String n) {}
    }
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

fun nullness(a: NullableSetter, b: NullableGetter) {
    a.name = "y"
//    ^^^^ K21002 java-property-without-setter
    a.name += "y" //~ K21002 java-property-without-setter
    b.name = "y" //~ K21002 java-property-without-setter
}

fun boxes(c: Boxed, d: Unboxed) {
    c.name = 1 //~ K21002 java-property-without-setter
    c.name++ //~ K21002 java-property-without-setter
    d.name = 1 //~ K21002 java-property-without-setter
}

fun arguments(e: InArgument, f: Generic<String>, g: Substituted, h: NarrowedSetter) {
    e.name = listOf("y") //~ K21002 java-property-without-setter
    f.name = "y" //~ K21002 java-property-without-setter
    g.name = "y" //~ K21002 java-property-without-setter
    h.name = "y" //~ K21002 java-property-without-setter
}
