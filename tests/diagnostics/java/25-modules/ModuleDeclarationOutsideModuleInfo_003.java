//! verdict: javac 25.0.5 reject h=7505c5500ae73daf compiler.err.module.decl.sb.in.module-info.java@2:1
module x { requires java.base; }
//~^ J25033 module-declaration-without-package
