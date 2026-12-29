//! verdict: kotlinc 2.4.20 reject h=f6676550c5aa8b43 UNRESOLVED_REFERENCE@87:23 UNRESOLVED_REFERENCE@89:18
// ===== file: org/gradle/api/Project.java =====
package org.gradle.api;

public interface Project {
    interface DependencyHandler {
        void add(String configuration, String dependency);
    }
    interface ConfigurationContainer {
        void create(String name);
    }
    DependencyHandler getDependencies();
    void dependencies(Runnable configure);
    ConfigurationContainer getConfigurations();
    void configurations(Runnable configure);
}
// ===== file: example/Receiver.java =====
package example;

public class Receiver {
    public String getLabel() { return "label"; }
    public void setLabel(String value) {}
    public int label(int value) { return value; }
}
// ===== file: example/Helper.java =====
package example;

public class Helper {
    public static final int VALUE = 1;
}
// ===== file: org/example/Functions.kt =====
package org.example
fun foo(): Int = 1
// ===== file: Use.kt =====
import org.gradle.api.Project
import example.Receiver
import example.Helper

@Suppress("K46001")
fun Project.probe() {
    dependencies.add("implementation", "a:b:1")
    configurations.create("x")
    this.dependencies.add("implementation", "a:b:1")
    this.configurations.create("x")
    dependencies(Runnable {})
    this.configurations(Runnable {})
}

fun Receiver.readLabels() {
    val implicit: String? = label
    val explicit: String? = this.label
}
fun Receiver.callLabel(): Int = label(1)
fun Receiver.callExplicitLabel(): Int = this.label(1)

@Suppress("K46001")
fun Project.localFunctionProperty() {
    fun dependencies(r: Runnable) { r.run() }
    dependencies.add("implementation", "a:b:1")
    dependencies(Runnable {})
}

fun Receiver.localFunctionWrite() {
    fun label(value: Int): Int = value
    label = "new"
    val read: String? = label
    val called: Int = label(1)
}

fun Receiver.copy(other: Receiver) {
    fun label(value: Int): Int = value
    label = other.label
}

object Routes { val size = 1 }

class Qualifiers {
    fun Routes(body: Runnable) { body.run() }
    fun org(x: Int): Int = x
    fun read(): Int {
        fun Helper(x: Int): Int = x
        return Routes.size + Helper.VALUE + org.example.foo()
    }
}

fun Project.missingMember() {
    this.dependencies.missing()
//~^ K06004
    dependencies.missing()
//~^ K06004
}
