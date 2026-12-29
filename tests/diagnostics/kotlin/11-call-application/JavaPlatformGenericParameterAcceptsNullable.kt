//! verdict: kotlinc 2.4.20 reject h=46b6c54c97588e0b ARGUMENT_TYPE_MISMATCH@47:15 ARGUMENT_TYPE_MISMATCH@51:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;
import java.lang.annotation.*;
@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD, ElementType.TYPE_USE})
public @interface NotNull {}
// ===== file: state/GroupState.java =====
package state;
import org.jetbrains.annotations.NotNull;
public interface GroupState<S> {
    void update(S newState);
    void updateStrict(@NotNull S newState);
}
// ===== file: state/Outer.java =====
package state;
import org.jetbrains.annotations.NotNull;
public class Outer<T> {
    public class Inner {
        public void set(T value) {}
        public void setStrict(@NotNull T value) {}
    }
    public Inner inner() { return new Inner(); }
}
// ===== file: state/Use.kt =====
package state
import kotlin.reflect.KProperty

operator fun <S> GroupState<S>.setValue(
    thisRef: Any?,
    property: KProperty<*>,
    value: S?,
): Unit = update(value)

fun <S : Any> boundedPlatform(state: GroupState<S>, value: S?) {
    state.update(value)
}

fun concretePlatform(state: GroupState<String>, value: String?) {
    state.update(value)
}

fun Outer<String>.Inner.enclosingPlatform(value: String?) {
    set(value)
    set(null)
    setStrict(value) //~ K11003
}

fun <S> GroupState<S>.strictRejectsNullable(value: S?): Unit =
    updateStrict(value) //~ K11003
