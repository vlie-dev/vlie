//! verdict: javac 27.0.1.1 reject h=09d64b2d94940008 compiler.err.illegal.record.component.name@2:14
record R(int hashCode) {}
      // ^^^^^^^^^^^^ J14011 public-object-method-name
