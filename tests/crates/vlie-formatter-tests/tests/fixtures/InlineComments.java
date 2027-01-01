import java.util.stream.* /* all */;
class A { int f(int a /* first */, int b /* second */) {
if (a > b) { return /* early */; }
loop: while (true) { break /* out */; }
g(/* empty */);
g(/* name = */ a, /* rest */ b);
return a /* left */ + /* right */ b; } }
class B{void f(){while(a){break
/* own line */ ;}
continue
/* own line */ /* and another */;}}
