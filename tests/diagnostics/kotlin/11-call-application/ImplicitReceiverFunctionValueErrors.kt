//! verdict: kotlinc 2.4.20 reject h=8d4e5ca3200a8dd8 UNRESOLVED_REFERENCE_WRONG_RECEIVER@8:15 NO_VALUE_FOR_PARAMETER@9:16 TOO_MANY_ARGUMENTS@10:22 ARGUMENT_TYPE_MISMATCH@11:19 UNRESOLVED_REFERENCE_WRONG_RECEIVER@17:27 UNSAFE_IMPLICIT_INVOKE_CALL@21:30 UNRESOLVED_REFERENCE_WRONG_RECEIVER@26:15 NO_VALUE_FOR_PARAMETER@27:16 TOO_MANY_ARGUMENTS@28:23 ARGUMENT_TYPE_MISMATCH@29:20 UNRESOLVED_REFERENCE_WRONG_RECEIVER@33:34 UNSAFE_IMPLICIT_INVOKE_CALL@36:37 UNSAFE_IMPLICIT_INVOKE_CALL@39:30 NONE_APPLICABLE@44:30 INFIX_MODIFIER_REQUIRED@47:30 INFIX_MODIFIER_REQUIRED@48:37 ARGUMENT_TYPE_MISMATCH@51:27 ARGUMENT_TYPE_MISMATCH@52:35 ARGUMENT_TYPE_MISMATCH@55:46 UNRESOLVED_REFERENCE@60:12 NONE_APPLICABLE@64:11 INITIALIZER_TYPE_MISMATCH@67:21 INFIX_MODIFIER_REQUIRED@67:30 INFIX_MODIFIER_REQUIRED@71:12 ARGUMENT_TYPE_MISMATCH@71:16 UNRESOLVED_REFERENCE_WRONG_RECEIVER@72:11 INFIX_MODIFIER_REQUIRED@75:12 UNSAFE_IMPLICIT_INVOKE_CALL@75:12 INFIX_MODIFIER_REQUIRED@78:12 UNSAFE_IMPLICIT_INVOKE_CALL@78:12
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Target
class Other
fun check(target: Target, other: Other, action: Target.(Int) -> String) {
    listOf(action).forEach {
        other.it(1) //~ K06011
        target.it() //~ K11002
        target.it(1, 2) //~ K11002
        target.it("no") //~ K11003
    }
}

class Box<T>
fun wrongTypeArgument(box: Box<Int>, actions: List<Box<String>.() -> Unit>) {
    actions.forEach { box.it() } //~ K06011
}

fun nullableFunction(target: Target, actions: List<(Target.(Int) -> String)?>) {
    actions.forEach { target.it(1) } //~ K12006
}

fun named(target: Target, other: Other, actions: List<Target.(Int) -> String>) {
    actions.forEach { act ->
        other.act(1) //~ K06011
        target.act() //~ K11002
        target.act(1, 2) //~ K11002
        target.act("no") //~ K11003
    }
}
fun namedGeneric(box: Box<Int>, actions: List<Box<String>.() -> Unit>) {
    actions.forEach { act -> box.act() } //~ K06011
}
fun namedNullable(target: Target, actions: List<(Target.(Int) -> String)?>) {
    actions.forEach { act -> target.act(1) } //~ K12006
}
fun nullableReceiver(target: Target?, actions: List<Target.(Int) -> String>) {
    actions.forEach { target.it(1) } //~ K12004
}
class Third
fun competingWrongReceiver(target: Third, actions: List<Other.(Int) -> String>) {
    fun Other.it(value: Int): Int = value
    actions.forEach { target.it(1) } //~ K11003
}
fun infixValue(target: Target, actions: List<Target.(Int) -> String>) {
    actions.forEach { target it 1 } //~ K06004
    actions.forEach { act -> target act 1 } //~ K06004
}
fun letArguments(target: Target, block: Target.(Int) -> String) {
    block.let { target.it("no") } //~ K11003
    block.let { act -> target.act("no") } //~ K11003
}
fun capturedNamedError(target: Target, action: Target.(Int) -> String) {
    class Inner { fun call() { target.action("no") } } //~ K11003
    Inner().call()
}
fun nonCallableValue(target: Target) {
    val action = 1
    target.action() //~ K06004
}
fun namedCompetingWrongReceiver(other: Other, act: Target.() -> Unit) {
    fun Target.act(x: Int) {}
    other.act() //~ K11003
}
fun infixResult(target: Target, act: Target.(Int) -> String) {
    val number: Int = target act 1 //~ K06004
    //~^ K08001
}
fun infixErrors(target: Target, other: Other, act: Target.(Int) -> String) {
    target act "no" //~ K11003
    other act 1 //~ K06011
}
fun infixNullable(target: Target?, act: Target.(Int) -> String) {
    target act 1 //~ K12008
}
fun infixNullableFunction(target: Target, act: (Target.(Int) -> String)?) {
    target act 1 //~ K12006
}
