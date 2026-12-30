class A{int run(int n,Object o)throws IOException{
for(int i=0,j=1;i<n;i++,j--){continue;}
for(;;)break;
for(final String s:names)use(s);
while(n>0)n--;
do{n++;}while(n<10);
do n++; while(n<10);
if(n==1)return 1;else if(n==2){return 2;}else return 3;
try(var a=open();var b=open()){use(a,b);}catch(IOException|RuntimeException e){throw e;}finally{close();}
synchronized(this){assert n>0:"n";}
outer:for(;;){break outer;}
switch(n){case 1,2:a();b();case 3:default:c();}
int k=switch(o){case Integer i when i>0->i;case String s->{yield s.length();}default->throw new X();};
return n>0?n:-n;
}}
