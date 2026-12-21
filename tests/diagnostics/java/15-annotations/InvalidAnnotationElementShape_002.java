//! verdict: javac 25.0.5 reject h=0d0af9ebba31d6ef compiler.err.intf.annotation.members.cant.have.params@2:35
@interface Tag { int count(String s, int n); }
              // ^^^^^^^^^^^^^^^^^^^^^^^^^^^ J15007 formal-parameters
