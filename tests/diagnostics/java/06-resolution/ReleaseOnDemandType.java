//! from: functionaljava/fj/Monoid.java, functionaljava/fj/P2.java
//! tests: J06003 release-on-demand-type
//! release: 17
//! expect: none
//! verdict: javac 27.0.1.1 accept h=63613dd3904abcbf
// ===== file: effects/IO.java =====
package effects;
public interface IO<T> { T run(); }
// ===== file: use/Read.java =====
package use;
import effects.*;
class Read {
    <T> IO<T> copy(IO<T> input) { return () -> input.run(); }
}
