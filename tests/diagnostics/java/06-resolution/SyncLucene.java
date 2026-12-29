//! from: apache/lucene@141dd7d5 core.tests/TestRuntimeDependenciesSane.java
//! tests: J06007 type-in-unrelated-module
//! verdict: javac 27.0.1.1 reject h=522355e9b5bfc576 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@18:30
// ===== file: hidden/index/Removed.java =====
// MODULE: :hidden ->
package index;
public class Removed {}
// ===== file: library/index/Directory.java =====
// MODULE: :library ->
package index;
public class Directory {}
// ===== file: app/SyncLucene.java =====
// MODULE: :app -> :library
import index.*;

class SyncLucene {
    Directory index;
    Object unavailable = new Removed(); //~ J06007 type-in-unrelated-module
}
