//! verdict: kotlinc 2.5.0 accept h=9bf5f4cd9c9f0676
//! at: K46001@22:26 K46001@29:38 K46001@32:28
//! tests: K06004 typed-context-parameter-bindings
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Api.java =====
package library;
public class Api {
    public interface Provider<T> { T get(); }
    public Provider<String> property(String name) { return () -> name; }
    public Object findProperty(String name) { return name; }
}
// ===== file: Use.kt =====
import library.Api
class Publisher { fun publishToCentral() {} }
class Signing { fun useGpgCmd() {} }
inline fun <reified T : Any> Api.configure(block: T.() -> Unit) {}
context(project: Api)
fun publish() { project.configure<Publisher> { publishToCentral() } }
context(project: Api)
fun version(): String? = project.property("a").get()
context(project: Api)
fun sign() {
    val useGpgCmd = project.findProperty("a") as String?
    project.configure<Signing> { if (useGpgCmd != null) useGpgCmd() }
}
context(project: Api)
val versionProperty: String? get() = project.property("a").get()
fun outer(api: Api) {
    context(project: Api)
    fun local(): String? = project.property("a").get()
    with(api) { local() }
}
class Session { fun version(): Int = 0 }
fun withDefault(session: Session) {
    context(session: Session)
    fun local(value: Int = session.version()): Int = value
    with(session) { local() }
}
