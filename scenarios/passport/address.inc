# Foundation Passport Founder's Edition, v2.4.0: from the account screen to
# the first receive address of the Segwit account (Account Tools -> Explore
# Addresses -> Segwit -> Receive, past its two notices). The address is
# read as text, in its groups of four, into $AT, and from the QR code its
# QR key shows into $A.

press   down
press   down
press   select
wait    region 14 46 202 210 ~ "Explore Addresses"     within 10s
press   down
press   down
press   select
wait    region 20 52 190 18 ~ "Address"                within 10s
press   select
wait    region 14 46 202 210 ~ "Change"                within 10s
press   select
wait    region 14 46 202 210 ~ "directional"           within 10s
press   select
wait    region 14 46 202 210 ~ "cannot"                within 10s
press   select
wait    region 14 46 202 210 ~ "reusing addresses"     within 10s
press   select
wait    region 14 80 190 180 ~ "Receive Address 0"     within 10s
settle  500ms                                          within 10s
capture A1 region 14 155 190 16 nospace
capture A2 region 14 172 190 16 nospace
capture A3 region 14 189 190 16 nospace
capture A4 region 14 206 190 16 nospace
env     AT $A1$A2$A3$A4
png     passport-address.png
press   select
capture A qr                                           within 10s
png     passport-address-qr.png
