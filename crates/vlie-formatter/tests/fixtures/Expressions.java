@interface Marker{int value()default 1;String[] names()default{"a","b"};}
record Point<T extends Number&Comparable<T>>(T x,T y)implements Shape{Point{check(x);}static int count;}
class A<T>extends B<T>implements C,D{static{init();}{setUp();}
A(int x){this(x,new int[]{1,2},new int[3][]);}
<U>U cast(Object o){return(U)(Object)o;}
Runnable r=()->{},s=this::run,t=int[]::new;
Function<A,B>g=(a)->a.b;BiFunction<A,B,C>h=(A a,B b)->{return a;};
Object o=new Object(){int y=~1;boolean z=!a;};
int m=a[i++]+--b*(c-d)<<2>>>1&3|4^5;boolean q=o instanceof String s&&s.isEmpty()||x!=y;
List<?super T>w;Map<String,int[]>[]v;@Nullable String u;java.lang.@NonNull String p;
void inner(){Outer.Inner<String>i=outer.new Inner<>();x+=1;x>>>=2;String.<T>valueOf(1);super.run();A.super.run();
Object veryLongVariableName=someCondition&&anotherConditionThatIsLong||yetAnotherConditionToCheck?firstPossibleResult:secondPossibleResult;
callWithManyArguments(firstArgumentOfTheCall,secondArgumentOfTheCall,thirdArgumentOfTheCall,fourthArgumentOfTheCall);}}
class G{void f(){new<T>A();x=A::<T>b;this.<T>f();}}
