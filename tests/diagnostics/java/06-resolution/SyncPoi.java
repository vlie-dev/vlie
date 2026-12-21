//! from: apache/poi@dfa08541 osgi/pom.xml
//! tests: J06007 type-in-unrelated-module
//! verdict: javac 25.0.5 reject h=b973435b0ffedb34 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@18:30
// ===== file: hidden/api/InternalSheet.java =====
// MODULE: :hidden ->
package api;
public class InternalSheet {}
// ===== file: library/api/Workbook.java =====
// MODULE: :library ->
package api;
public class Workbook {}
// ===== file: app/SyncPoi.java =====
// MODULE: :app -> :library
import api.*;

class SyncPoi {
    Workbook book;
    Object unavailable = new InternalSheet(); //~ J06007 type-in-unrelated-module
}
