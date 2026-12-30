//! tests: J25021 outside-the-exported-api
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=fb0df5b5b717b3ba
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/internal/Ann.java =====
package m.internal;

public @interface Ann {}
// ===== file: m/m/internal/Sub.java =====
package m.internal;

public final class Sub extends m.api.Seal {}
// ===== file: m/m/api/Seal.java =====
package m.api;

public sealed class Seal permits m.internal.Sub {}
// ===== file: m/m/api/A.java =====
package m.api;

import java.util.List;
import m.internal.Ann;
import m.internal.I;

public class A {
    private I hidden;
    I packaged;
    private I secret() { return null; }
    I local() {
        I inBody = new I();
        Object anonymous = new Object() {
            public I leak() { return null; }
        };
        return inBody;
    }
    public Object initialized = new I();
    public void receiver(A this) {}
    public <T> T variable() { return null; }
    public List<?> unbounded() { return null; }
    @Ann
    public void undocumented(@Ann int count) {}
    public interface Api {
        private I helper() { return null; }
    }
    public enum Kind {
        ONE {
            public I leak() { return null; }
        };
        Kind() {}
    }
    private static class Hidden {
        public I field;
    }
    static class Packaged {
        public I field;
    }
}
