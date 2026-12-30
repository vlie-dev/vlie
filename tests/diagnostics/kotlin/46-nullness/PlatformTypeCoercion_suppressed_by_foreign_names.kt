//! tests: K46001 suppressed-by-foreign-names
// ===== file: PlatformBox.java =====
package test;

public class Box {}

public class Factory {
    public Box make() {
        return new Box();
    }
}

// ===== file: SuppressLint.kt =====
package android.annotation

annotation class SuppressLint(vararg val value: String)
// ===== file: consumer.kt =====
package test

import android.annotation.SuppressLint

@Suppress("NullAway")
fun byNullAway(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("nullness")
fun byVlieOrChecker(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("nullness:assignment")
fun byCheckerKey(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("HasPlatformType")
fun byDetektBare(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("detekt:HasPlatformType")
fun byDetektColon(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("detekt.HasPlatformType")
fun byDetektDot(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("detekt:potential-bugs:HasPlatformType")
fun byDetektRuleset(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("detekt:invented:HasPlatformType")
fun wrongDetektRulesetReports(factory: Factory): Box {
    val b: Box = factory.make()
              // ^^^^^^^^^^^^^^ K46001
    return b
}

@SuppressLint("UnknownNullness")
fun byAndroidSuppressLint(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

fun byAndroidNoInspection(factory: Factory, x: Int): Int {
    //noinspection UnknownNullness
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

@Suppress("nullaway")
fun wrongCaseReports(factory: Factory): Box {
    val b: Box = factory.make()
              // ^^^^^^^^^^^^^^ K46001
    return b
}

fun unsuppressedReports(factory: Factory): Box {
    val b: Box = factory.make()
              // ^^^^^^^^^^^^^^ K46001
    return b
}
