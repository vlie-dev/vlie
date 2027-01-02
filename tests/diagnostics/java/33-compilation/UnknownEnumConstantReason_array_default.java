//! release: 25
//! tests: J33056 enum-class-in-a-completed-annotation-interface-not-found
//! compilation: J33056 J33057
//! verdict: javac 25.0.5 accept h=0b15ea2ed1c59573 compiler.warn.unknown.enum.constant@0:0 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0
// javac --release 8 -g:none: package p; public enum Choice { A, B }
// package p; public @interface Config { Choice[] value() default {Choice.A, Choice.B}; }
// Only the annotation interface is available to this compilation.
// ===== file: classfiles/p/Config.class =====
cafebabe00000034000d070002010008702f436f6e666967070004010010
6a6176612f6c616e672f4f626a65637407000601001f6a6176612f6c616e
672f616e6e6f746174696f6e2f416e6e6f746174696f6e01000576616c75
6501000d28295b4c702f43686f6963653b010011416e6e6f746174696f6e
44656661756c7401000a4c702f43686f6963653b01000141010001422601
000100030001000500000001040100070008000100090000000d5b000265
000a000b65000a000c0000
// ===== file: Use.java =====
class Use {
    Class<?> config = p.Config.class;
}
