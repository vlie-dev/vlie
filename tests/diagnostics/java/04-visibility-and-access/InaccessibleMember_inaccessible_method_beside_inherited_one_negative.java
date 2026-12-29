//! tests: J04001 inaccessible-method-beside-inherited-one
//! expect: none
//! from: jetty DefaultServlet, spring-framework AotApplicationContextInitializerTests
//! verdict: javac 27.0.1.1 accept h=e983cc4478c54af9
// ===== file: lib/Servlet.java =====
package lib;

public abstract class Servlet {
    public String getInitParameter(String name) {
        return name;
    }
}
// ===== file: lib/ResourceServlet.java =====
package lib;

public abstract class ResourceServlet extends Servlet {
    private String getInitParameter(String name, String... deprecated) {
        return getInitParameter(name);
    }
}
// ===== file: lib/Initializer.java =====
package lib;

public interface Initializer<C extends CharSequence> {
    void initialize(C context);
}
// ===== file: lib/AotInitializer.java =====
package lib;

public interface AotInitializer<C extends CharSequence> extends Initializer<C> {
    static <C extends CharSequence> AotInitializer<C> forNames(String... names) {
        return context -> initialize(context, names);
    }

    private static <C extends CharSequence> void initialize(C context, String... names) {}
}
// ===== file: app/DefaultServlet.java =====
package app;

import lib.AotInitializer;
import lib.ResourceServlet;

public class DefaultServlet extends ResourceServlet {
    @Override
    public String getInitParameter(String name) {
        String value = super.getInitParameter(name);
        return value;
    }

    void run() {
        AotInitializer.<String>forNames("a").initialize("context");
    }
}
