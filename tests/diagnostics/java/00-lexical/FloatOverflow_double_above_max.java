//! verdict: javac 27.0.1.1 reject h=e99393804393c0e6 compiler.err.fp.number.too.large@2:22
class A { double d = 1.7976931348623157e309; }
                  // ^^^^^^^^^^^^^^^^^^^^^^ J00029 double-above-max
