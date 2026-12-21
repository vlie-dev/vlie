//! verdict: javac 25.0.5 reject h=a648467cfe3f6797 compiler.err.intf.annotation.members.cant.have.params@2:33
@interface A { String value(int p); }
            // ^^^^^^^^^^^^^^^^^^^^ J15007 formal-parameters
