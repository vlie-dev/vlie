// ===== file: p/Marker.java =====
package p;

public @interface Marker {}
// ===== file: p/Nested.java =====
package p;

public class Nested {}
// ===== file: p/Outer.java =====
package p;

// A class's members are not in scope in its header.
@Marker
class Outer<T extends Nested> extends Nested {
    @Marker Nested own;

    @interface Marker {}

    static class Nested {}
}
