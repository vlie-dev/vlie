// ===== file: math/Constants.java =====
package math;

public class Constants {
    public static final double PI = 3.14159;
}

// ===== file: science/Constants.java =====
package science;

public class Constants {
    public static final double PI = 3.14159265;
}

// ===== file: DuplicateStaticSingleImport.java =====
package com.example;

import static math.Constants.PI;
import static science.Constants.PI;

class UsePI {
    double pi = PI;
}
