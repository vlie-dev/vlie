//! tests: K11002 unknown-receiver
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// No standalone verdict: embedded class files depend on types supplied only in the edit.
// ===== file: Route.java =====
package a;
public interface Route {
    interface Context {}
    interface After {
        void apply(Context ctx, Object result, Throwable failure);
    }
}

// ===== file: classfiles/a/ExternalSlot.class =====
cafebabe0000003d000701000e612f45787465726e616c536c6f740700010100
106a6176612f6c616e672f4f626a65637407000301000b676574436170747572
656401000d28294c612f4d697373696e673b0421000200040000000000010401
0005000600000000

// ===== file: classfiles/a/ExternalSub.class =====
cafebabe0000003d000501000d612f45787465726e616c53756207000101000e
612f4d697373696e67436c6173730700030421000200040000000000000000

// ===== file: missing.kt =====
package a

typealias Delayed = Missing

// ===== file: main.kt =====
package a

// ExternalSlot's binary getter returns Missing, and ExternalSub extends
// MissingClass. Both declarations are absent until the edit.
class Slot<T : Any>(val captured: T)
fun <T : Any> slot(): Slot<T> = TODO()

abstract class Sub : Missing {
//~^ K06001
    fun inside(ctx: Route.Context, known: Any) {
        apply(ctx, "res", null)
        with(known) { apply(ctx, "res", null) }
        fun plain() {}
        plain(1)
//      ^ K11002
    }
}

fun concreteSlot(ctx: Route.Context) {
    val afterSlot = slot<Sub>()
    afterSlot.captured.apply(ctx, "res", null)
}

fun binarySlot(afterSlot: ExternalSlot, ctx: Route.Context) {
    afterSlot.captured.apply(ctx, "res", null)
}

fun binaryHierarchy(sub: ExternalSub, ctx: Route.Context) {
    sub.apply(ctx, "res", null)
}

fun <T : Sub> boundedSlot(slot: Slot<T>, ctx: Route.Context) {
    slot.captured.apply(ctx, "res", null)
}

fun <T : Missing> T.implicit(ctx: Route.Context) {
//       ^ K06001
    apply(ctx, "res", null)
}

fun <T : Missing> insideLambda(missing: T, ctx: Route.Context) {
//       ^ K06001
    with(missing) { apply(ctx, "res", null) }
}

fun <T> openBound(x: T, ctx: Route.Context) where T : () -> Unit, T : Delayed {
    x.apply(ctx, "res", null)
}

fun <T> reversedOpenBound(x: T, ctx: Route.Context) where T : Delayed, T : () -> Unit {
    x.apply(ctx, "res", null)
}

fun knownImplicitWrongArity(value: Any, ctx: Route.Context) {
    with(value) { apply(ctx, "res", null) }
//                ^ K11002
}

fun knownGenericWrongArity(value: Slot<Any>, ctx: Route.Context) {
    value.apply(ctx, "res", null)
//  ^ K11002
}

fun knownSlot(ctx: Route.Context) {
    val afterSlot = slot<Route.After>()
    afterSlot.captured.apply(ctx, "res", null)
}

fun <T : Missing> check(slot: Slot<T>, ctx: Route.Context) {
//       ^ K06001
    slot.captured.apply(ctx, "res", null)
    slot.captured.also(ctx, "res")
}

fun <T : Route.After> knownBound(slot: Slot<T>, ctx: Route.Context) {
    slot.captured.apply(ctx, "res", null)
}

fun knownWrongArity(value: Any, ctx: Route.Context) {
    value.apply(ctx, "res", null)
//  ^ K11002
}

// ===== after edit: missing.kt =====
package a

typealias Delayed = Missing
abstract class MissingClass : Missing

interface Missing {
    fun apply(ctx: Route.Context, result: String, failure: Throwable?)
    fun also(ctx: Route.Context, result: String)
}
