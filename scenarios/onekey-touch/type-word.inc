# OneKey Touch: one word ($W) on the recovery phrase keyboard, then the
# tick. A QWERTY layout of 26 keys (the letters that cannot come next
# are greyed out); each key is one letter, so `multitap` types the word a
# tap per letter (a letter repeated waits `gap` between its taps).
multitap "$W" q=22,616 w=70,616 e=118,616 r=166,616 t=214,616 y=262,616 u=311,616 i=359,616 o=407,616 p=455,616 a=38,690 s=88,690 d=138,690 f=188,690 g=238,690 h=288,690 j=338,690 k=388,690 l=438,690 z=89,764 x=139,764 c=189,764 v=239,764 b=289,764 n=339,764 m=389,764 gap 300ms
touch   447 764
settle  300ms within 10s
