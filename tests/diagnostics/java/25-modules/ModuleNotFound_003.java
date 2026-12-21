//! verdict: javac 25.0.5 reject h=61128c55e5dc5308 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.module.not.found@2:28 compiler.err.module.not.found@2:50
module x { requires missing.dep; requires another.missing; }
        // ^^^^^^^^^^^^^^^^^^^^^ J25001 requires-unknown-module
                              // ^^^^^^^^^^^^^^^^^^^^^^^^^ J25001 requires-unknown-module
//~^^^ J25033 module-declaration-in-another-file
