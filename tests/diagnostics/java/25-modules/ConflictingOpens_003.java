//! verdict: javac 25.0.5 reject h=7ae893dc31fe489f compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.warn.module.not.found@3:29 compiler.err.conflicting.opens@3:42 compiler.warn.module.not.found@3:50
//! varies: one package opened to different target modules
module x { opens com.foo to m1; opens com.foo to m2; }
                             // ^^^^^^^^^^^^^^^^^^^^ J25005 qualified-to-different-targets
//~^^ J25033 module-declaration-in-another-file
//~^^^ J25034
//~^^^^ J25034
