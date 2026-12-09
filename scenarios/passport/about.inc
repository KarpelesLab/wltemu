# Foundation Passport Founder's Edition, v2.4.0: from the account screen to
# Settings (left of the account) -> Device -> About, the master fingerprint
# read into $FP, and back to the account screen.

press   left
wait    region 40 46 165 210 ~ "Advanced"              within 10s
press   select
wait    region 40 46 165 210 ~ "Change PlN"            within 10s
repeat  5
press   down
end
press   select
wait    region 14 46 190 210 ~ "Master Fingerprint"    within 10s
settle  500ms                                          within 10s
capture FP region 14 85 190 13 nospace
png     passport-about.png
press   back
press   back
# Settings is a top-level page (its back key is the power-off): right
# goes back to the account.
wait    region 40 46 165 210 ~ "Advanced"              within 10s
press   right
wait    region 14 46 202 210 ~ "Account Tools"         within 10s
