//! language-version: 2.2
//! options: -P=plugin:org.jetbrains.kotlin.samWithReceiver:annotation=probe.ImplicitReceiver -P=plugin:org.jetbrains.kotlin.assignment:annotation=probe.Assignable
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=7784e73084b5dd95
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: probe/ImplicitReceiver.java =====
package probe;
import java.lang.annotation.*;
@Retention(RetentionPolicy.CLASS)
@Target(ElementType.TYPE)
public @interface ImplicitReceiver {}
// ===== file: probe/Action.java =====
package probe;
@ImplicitReceiver
public interface Action<T> {
    void execute(T target);
}
// ===== file: probe/Assignable.java =====
package probe;
import java.lang.annotation.*;
@Retention(RetentionPolicy.CLASS)
@Target(ElementType.TYPE)
public @interface Assignable {}
// ===== file: probe/Property.java =====
package probe;
@Assignable
public interface Property<T> {
    void assign(T value);
}
// ===== file: probe/Batch.java =====
package probe;
import java.util.List;
public interface Batch {
    void add(Action<? super String> action);
    Property<List<String>> getOptions();
}
// ===== file: probe/Registry.java =====
package probe;
public interface Registry {
    void configure(Action<? super Batch> action);
}
// ===== file: Configure.kt =====
package probe

fun configure(registry: Registry, action: Action<in String>) {
    registry.configure {
        add(action::execute)
        options = listOf("enabled")
    }
}

fun interface ReceiverAction { fun String.run() }
fun interface SuspendReceiverAction { suspend fun String.run() }

fun take(action: ReceiverAction) {}
fun takeSuspend(action: SuspendReceiverAction) {}

fun declaredReceiverTargets(action: Action<in String>) {
    take(action::execute)
    takeSuspend(action::execute)
}
