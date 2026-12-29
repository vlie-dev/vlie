//! tests: J07001 lombok-utility-class-members-are-static
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1a8c0a7b0eee6326
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/UtilityClass.java =====
package lombok.experimental;
public @interface UtilityClass {}
// ===== file: p/Util.java =====
package p;

import lombok.experimental.UtilityClass;

@UtilityClass
class Util {
    int counter;

    int twice(int x) {
        return 2 * x;
    }
}
// ===== file: p/Use.java =====
package p;

class Use {
    static int run() {
        Util.counter++;
        return Util.twice(Util.counter);
    }
}
