//! language-version: 2.3
//! kotlin-compiler: 2.3.10
//! tests: K46001 platform-type
//! verdict: kotlinc 2.3.10 accept h=02a7c3812b3229c6
// ===== file: org/jetbrains/annotations/Unmodifiable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Unmodifiable {}

// ===== file: a/Lists.java =====
package a;

import java.util.List;
import org.jetbrains.annotations.Unmodifiable;

public class Lists {
    @Unmodifiable
    public List<String> list() { return List.of(); }
}

// ===== file: usage.kt =====
import a.Lists

fun mutate(lists: Lists) {
    lists.list().add("x") //~ K46001 platform-type
}

fun initializer(lists: Lists) {
    val values: MutableList<String> = lists.list() //~ K46001 platform-type
}
