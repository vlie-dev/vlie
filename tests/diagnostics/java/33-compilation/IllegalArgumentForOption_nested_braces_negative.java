//! tests: J33010 module-source-path-with-a-whole-star-segment
//! varies: nested brace alternatives around a whole-segment star pattern
//! options: --module-source-path={a,{b,c}}/*/src
//! verdict: javac 27.0.1.1 reject h=ec6cfd7cad0efcf9 compiler.err.not.in.module.on.module.source.path@5:1
class NestedBraceModuleSourcePath {
//~^ J25046 file-outside-every-module-directory
}
