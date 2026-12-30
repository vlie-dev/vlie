//! tests: J33010 module-source-path-with-a-whole-star-segment
//! options: --module-source-path={a,b}/*/src
//! verdict: javac 27.0.1.1 reject h=da78098035475148 compiler.err.not.in.module.on.module.source.path@4:1
class ValidModuleSourcePath {
//~^ J25046 file-outside-every-module-directory
}
