//! from: commonmark/commonmark-java@eca6b4ff commonmark-ext-autolink/AutolinkPostProcessor.java
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f706ab994dbb2cc8
// ===== file: library/link/Extractor.java =====
// MODULE: :library ->
package link;
public class Extractor {}
// ===== file: app/SyncCommonmarkJava.java =====
// MODULE: :app -> :library
import link.Extractor;

class SyncCommonmarkJava {
    Extractor links = new Extractor();
}
