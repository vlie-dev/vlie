//! verdict: kotlinc 2.4.20 accept h=df60176e91373828
// ===== file: j/Provider.java =====
package j;

public interface Provider<T> { T get(); }
// ===== file: j/Tasks.java =====
package j;

public interface Tasks {}
// ===== file: j/Host.java =====
package j;

public interface Host { Tasks getTasks(); }
// ===== file: Use.kt =====
import j.Host
import j.Provider
import j.Tasks

val Tasks.name: Provider<String> get() = TODO()

fun use(host: Host): String = host.tasks.name.get() //~ K46001
//~^ K46001
