//! verdict: javac 27.0.1.1 reject h=931dc77229c79aaf compiler.err.qualified.new.of.static.class@2:44
class Outer { static class S {} void f() { this.new S(); } }
                                        // ^^^^^^^^^^^^ J07004 static-member-class
