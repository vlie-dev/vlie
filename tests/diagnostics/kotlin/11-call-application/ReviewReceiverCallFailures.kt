//! verdict: kotlinc 2.5.0 reject h=36679fef820da096 CANNOT_INFER_PARAMETER_TYPE@9:10 CANNOT_INFER_PARAMETER_TYPE@12:5 TOO_MANY_ARGUMENTS@19:86 TOO_MANY_ARGUMENTS@21:46 TOO_MANY_ARGUMENTS@23:32 NO_VALUE_FOR_PARAMETER@24:33
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Path<T>
fun <T> Path<*>.traverse(): Path<T> = TODO()
fun <T> make(): T = TODO()
fun discard(root: Path<*>) {
    root.traverse() //~ K10003
}
fun discardGeneric() {
    make() //~ K10003
}
fun typed(root: Path<*>): Path<String> = root.traverse()
fun <R> awaitTrigger(trigger: () -> R, callback: (triggered: () -> Unit) -> Unit): R {
    callback { }
    return trigger()
}
fun <R> invalidTriggered(trigger: () -> R): R = awaitTrigger(trigger) { done -> done(1) } //~ K11002
fun captured() {
    listOf({ 1 }, { 2 }).forEach { it.invoke(1) } //~ K11002
}
fun ordinary(f: () -> Int) { f(1) } //~ K11002
fun missing(f: (Int) -> Unit) { f() } //~ K11002
fun valid(f: () -> Int) { f(); f.invoke() }
