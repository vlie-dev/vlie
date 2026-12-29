//! tests: K13016 open-java-class
//! tests: K13004 open-java-member
//! expect: none
// ===== file: j/JBase.java =====
package j;
public class JBase {
    public String getName() { return "j"; }
}
// ===== file: k/K.kt =====
package k

import j.JBase

// A Java class or method is open unless it is `final`, in source and on the
// classpath alike, so Kotlin extends and overrides it with no `open`.
class K : JBase() {
    override fun getName(): String = "k"
}

class Failure : RuntimeException()

class Worker : Thread() {
    override fun run() {}
}
