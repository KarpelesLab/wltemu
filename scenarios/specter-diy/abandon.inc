# Specter DIY: "abandon x11 about" typed on the touch keyboard from the
# main menu ("Enter recovery phrase"), the keys generated, ending at
# `checkpoint keyed`. Follows setup.inc (restore.wlt, passphrase.wlt).

# -- the recovery phrase ------------------------------------------------------
touch   240 224                                   # Enter recovery phrase
settle  1s within 30s
png     keyboard.png
repeat 11
  multitap abandon q=25,573 w=71,573 e=119,573 r=167,573 t=214,573 y=262,573 u=309,573 i=357,573 o=404,573 p=451,573 a=28,637 s=79,637 d=131,637 f=184,637 g=237,637 h=290,637 j=343,637 k=396,637 l=449,637 z=31,701 x=90,701 c=149,701 v=208,701 b=268,701 n=327,701 m=387,701
  touch 237 765                                   # Next word
end
multitap about q=25,573 w=71,573 e=119,573 r=167,573 t=214,573 y=262,573 u=309,573 i=357,573 o=404,573 p=451,573 a=28,637 s=79,637 d=131,637 f=184,637 g=237,637 h=290,637 j=343,637 k=396,637 l=449,637 z=31,701 x=90,701 c=149,701 v=208,701 b=268,701 n=327,701 m=387,701
settle  500ms within 10s
png     phrase.png
touch   397 765                                   # Done
# "Generating keys... Please wait until the process is complete."
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s
wait    region 45 205 390 20 != 48a9f13a9ede839c within 300s
settle  2s within 60s
png     generated.png
checkpoint keyed
