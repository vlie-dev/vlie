//! tests: J04002 external-constructor-and-reference-signatures
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b5de99f00af80ab0
// ===== file: api/module-info.java =====
module api {
    exports api;
}
// ===== file: api/api/Api.java =====
package api;

public class Api {
    public static api.hidden.Hidden make() { return null; }
    public static Visible visible() { return null; }
    public static api.hidden.Hidden accept(api.hidden.Hidden h) { return h; }
}
// ===== file: api/api/Box.java =====
package api;

public class Box<T> {
    public Box(api.hidden.Hidden h) {}
}
// ===== file: api/api/Maker.java =====
package api;

public interface Maker {
    Box<String> create(Visible h);
}
// ===== file: api/api/Action.java =====
package api;

public interface Action {
    Object apply(Visible h);
}
// ===== file: api/api/Visible.java =====
package api;

public class Visible extends api.hidden.Hidden {}
// ===== file: api/api/hidden/Hidden.java =====
package api.hidden;

public class Hidden {}
// ===== file: client/module-info.java =====
module client {
    requires api;
}
// ===== file: client/client/Use.java =====
package client;
import api.*;

class Use {
    void use() {
        Box<String> box = new Box<>(Api.make());
        Maker maker = Box<String>::new;
        Box<String> made = maker.create(Api.visible());
        Action action = Api::accept;
        Object result = action.apply(Api.visible());
    }
}
