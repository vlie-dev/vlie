//! verdict: javac 27.0.1.1 reject h=8be0d38626791bd9 compiler.err.intf.annotation.members.cant.have.type.params@2:17
@interface A { <T> String v(); }
            // ^^^^^^^^^^^^^^^ J15007 type-parameters
