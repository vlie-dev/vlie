// ===== file: lib/Outer.java =====
package com.example.lib;

public class Base {
    public static int INHERITED_CONST = 1;
    public static int HIDDEN_CONST = 2;

    public static class InheritedNested {
    }
}

public class Outer extends Base {
    private static int HIDDEN_CONST = 3;

    public static class DirectNested {
        public static int VALUE = 4;
    }

    private static class Secret {
    }
}

// ===== file: other/Target.java =====
package com.example.other;

public class Target {
}

// ===== file: app/Main.java =====
package com.example.app;

import com.example.lib.Outer;
import com.example.lib.Outer.*;
import static com.example.lib.Outer.*;
import com.example.other.Target;

class Main {
    static class Target {
    }

    void test() {
        int a = DirectNested.VALUE;
        int b = INHERITED_CONST;
        Object c = InheritedNested;
        Object d = Target;
        Object e = Outer.Secret;
        int f = com.example.lib.Outer.DirectNested.VALUE;
    }
}
