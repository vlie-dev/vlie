// ===== file: pkg/Owner.java =====
package pkg;

public class Owner {
    public static final int VALUE = 1;
}

// ===== file: DuplicateStaticSingleImport_Unresolved.java =====
package com.example;

import static pkg.Owner.VALUE;
import static missing.Other.VALUE;

class UseValue {
    int v = VALUE;
}
