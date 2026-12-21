//! verdict: javac 25.0.5 reject h=a3dd22eb07c4f979 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.expected@2:13
module foo { @Bar requires java.base; }
          // ^ J01039 annotation-on-directive
//~^^ J25033
