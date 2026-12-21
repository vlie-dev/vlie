// ===== file: com/example/Foo.java =====
package com.example;

public class Foo {
    public static int VALUE = 42;
}

// ===== file: UnresolvedImport_StaticMember.java =====
package com.example.app;

import static com.missing.Clazz.CONSTANT;

class UseConstant {
    int x = CONSTANT;
}
