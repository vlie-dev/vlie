//! tests: J30002 lambda-argument-of-overloaded-call
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=1f77995edcbe1e65 compiler.warn.has.been.deprecated@44:33 compiler.warn.has.been.deprecated@46:57
// ===== file: lib/Jenkins.java =====
package lib;

public class Jenkins {
    @Deprecated
    public java.util.List<Object> getExtensionList(String name) { return null; }

    public <T> java.util.List<T> getExtensionList(Class<T> type) { return null; }
}
// ===== file: lib/Rule.java =====
package lib;

public class Rule {
    public Jenkins jenkins;
}
// ===== file: lib/Extension.java =====
package lib;

public class Extension {
    public interface Step { void run(Rule r) throws Throwable; }

    public interface Step2<T extends java.io.Serializable> { T run(Rule r) throws Throwable; }

    public void then(Step... steps) throws Throwable { }

    public <T extends java.io.Serializable> T then(Step2<T> s) throws Throwable { return null; }
}
// ===== file: Use.java =====
// A deprecated method called in the body of a lambda passed to an
// overloaded, variable-arity method is a use javac reports once it has
// attributed the lambda against `then(Step...)`, the method it selects.
import java.util.Collection;
import lib.Extension;

class Use {
    Extension rjr = new Extension();

    void m() throws Throwable {
        var name = Use.class.getName();
        rjr.then(r -> {
            Object a = r.jenkins.getExtensionList(name);
//                              ^ J30002 lambda-argument-of-overloaded-call
            System.out.println((Collection<?>) r.jenkins.getExtensionList(name));
//                                                      ^ J30002 lambda-argument-of-overloaded-call
            Object b = r.jenkins.getExtensionList(String.class);
        });
    }
}
