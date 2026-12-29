//! tests: K12001 java-not-null-type-variable
//! verdict: kotlinc 2.4.20 reject h=a6869adabfa446af INITIALIZER_TYPE_MISMATCH@41:19 INITIALIZER_TYPE_MISMATCH@42:19
// Kotlin reads Java's `@NotNull T` as `T & Any`, whatever the receiver's
// argument for `T` is, and reads a bare `T` with platform nullability.
// ===== file: org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.TYPE_USE})
public @interface NotNull {}
// ===== file: p/Box.java =====
package p;

import org.jetbrains.annotations.NotNull;

public class Box<T> {
    @NotNull public T some() { throw new RuntimeException(); }
    public T any() { throw new RuntimeException(); }
    public void putSome(@NotNull T value) {}
    public void putAny(T value) {}
}
// ===== file: q/Use.kt =====
package q

import p.Box

class Sub : Box<String?>()

fun reads(plain: Box<String>, open: Box<String?>, sub: Sub): Int {
    val a: String = plain.some()
    val b: String = open.some()
    val c: String = sub.some()
    val d: String = plain.any() //~ K46001
    return a.length + b.length + c.length + d.length + open.some().length + sub.some().length
}

fun <T> generic(box: Box<T>): Any = box.some()

fun rejected(open: Box<String?>, sub: Sub): Int {
    val a: String = open.any() //~ K12001
    val b: String = sub.any() //~ K12001
    return a.length + b.length
}

fun writes(plain: Box<String>, open: Box<String?>, value: String?) {
    plain.putSome("")
    open.putSome("")
    open.putAny(value)
}
