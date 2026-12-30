//! expect: none
//! options: -P=plugin:org.jetbrains.kotlin.samWithReceiver:annotation=org.gradle.api.HasImplicitReceiver
//! verdict: kotlinc 2.4.20 accept h=a0230dca4af75e5b
// Regression for #2795: Gradle Action SAM lambdas use their argument as the
// implicit receiver when the sam-with-receiver compiler plugin configures
// `org.gradle.api.HasImplicitReceiver`.
// ===== file: org/gradle/api/HasImplicitReceiver.java =====
package org.gradle.api;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.TYPE)
public @interface HasImplicitReceiver {}
// ===== file: org/gradle/api/Action.java =====
package org.gradle.api;
@HasImplicitReceiver
public interface Action<T> {
    void execute(T t);
}
// ===== file: org/gradle/process/ExecSpec.java =====
package org.gradle.process;
public interface ExecSpec {
    void executable(String path);
}
// ===== file: org/gradle/process/ExecOperations.java =====
package org.gradle.process;
import org.gradle.api.Action;
public interface ExecOperations {
    void exec(Action<? super ExecSpec> action);
}
// ===== file: BuildLogic.kt =====
import org.gradle.process.ExecOperations

fun runExec(ops: ExecOperations) {
    ops.exec { executable("a") }
}
