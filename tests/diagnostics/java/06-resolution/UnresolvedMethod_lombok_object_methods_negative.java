//! tests: J06005 lombok-tostring-equals-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6afc1d068d8c1f71
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/ToString.java =====
package lombok;
public @interface ToString {}
// ===== file: lombok/EqualsAndHashCode.java =====
package lombok;
public @interface EqualsAndHashCode {}
// ===== file: lombok/With.java =====
package lombok;
public @interface With {}
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter {}
// ===== file: lombok/experimental/Tolerate.java =====
package lombok.experimental;
public @interface Tolerate {}
// ===== file: p/Shown.java =====
package p;

import lombok.EqualsAndHashCode;
import lombok.ToString;

@ToString
@EqualsAndHashCode
class Shown {
    int a;
}
// ===== file: p/Point.java =====
package p;

import lombok.With;

@With
record Point(int x, String label) {}
// ===== file: p/Tolerant.java =====
package p;

import lombok.Getter;
import lombok.experimental.Tolerate;

@Getter
class Tolerant {
    int a;

    @Tolerate
    public int getA(String unit) {
        return 0;
    }
}
// ===== file: p/Use.java =====
package p;

class Use extends Shown {
    boolean run(Shown s, Point p, Tolerant t) {
        Point moved = p.withX(1).withLabel("l");
        return canEqual(s) && s.equals(moved) && s.hashCode() == t.getA() + t.getA("u");
    }
}
