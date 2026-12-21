//! verdict: javac 25.0.5 reject h=b2f8eee6a41828c9 compiler.err.throws.not.allowed.in.intf.annotation@2:38
@interface C { String value() throws Exception; }
            // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J15007 throws-clause
