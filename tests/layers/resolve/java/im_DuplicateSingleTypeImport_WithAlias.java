// ===== file: pkgA/Foo.java =====
package pkgA;

public class Foo {}

// ===== file: pkgB/Foo.java =====
package pkgB;

public class Foo {}

// ===== file: DuplicateSingleTypeImport_WithAlias.java =====
package com.example;

import pkgA.Foo;
import pkgB.Foo;

class UseFoo {
    Foo f;
}
