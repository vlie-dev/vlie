//! verdict: javac 25.0.5 reject h=f015a6bed6ef52ee compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.invalid.module.directive@2:14
module foo { invalid foo.bar; }
          // ^^^^^^^ J01020 unknown-directive
//~^^ J25033
