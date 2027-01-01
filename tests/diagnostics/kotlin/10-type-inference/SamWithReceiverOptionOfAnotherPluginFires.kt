//! options: -P=plugin:org.example.samWithReceiver:annotation=org.gradle.api.HasImplicitReceiver
//! verdict: kotlinc 2.5.0 reject h=3585795ebda032f5 UNRESOLVED_REFERENCE@33:16
// A plugin takes only the options under its exact id. Another plugin's
// `annotation` gives an `Action` lambda no receiver, so its parameter stays
// `it` and a bare `executable("a")` call reports K06004.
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

fun runExecWithoutPlugin(ops: ExecOperations) {
    ops.exec { executable("a") } //~ K06004
    ops.exec { it!!.executable("a") }
}
