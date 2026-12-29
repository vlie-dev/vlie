//! from: derive4j/derive4j@3be949de processor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6512e369b7b0d364
// ===== file: library/generate/Visitor.java =====
// MODULE: :library ->
package generate;
public class Visitor {}
// ===== file: app/SyncDerive4j.java =====
// MODULE: :app -> :library
import generate.Visitor;

class SyncDerive4j {
    Visitor create() { return new Visitor(); }
}
