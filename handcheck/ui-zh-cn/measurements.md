# zh-CN UI hand check — measurements

Fixture: the offline route-mocked fixture from `apps/polyclave-app/ui/tests/i18n-zh-cn.mjs` (no real daemon or user data), `pc-lang=zh-CN`, Playwright with system Chrome, build of `a170fa0`.

Overflow = elements with `scrollWidth > clientWidth + 1` and computed `overflow-x: visible`.

```
desktop-1440 .evidence visible-overflow elements: 0
desktop-1440 .inspector visible-overflow elements: 0
desktop-1440 .card.decision visible-overflow elements: 0
desktop-1440 review status chip: 待评审
desktop-1440 .statusbar visible-overflow elements: 0
desktop-1440 #modal visible-overflow elements: 0
desktop-1440 document scrollWidth 1440 (viewport 1440)
phone-375 .evidence visible-overflow elements: 0
phone-375 .inspector visible-overflow elements: 0
phone-375 .card.decision visible-overflow elements: 0
phone-375 review status chip: 待评审
phone-375 .statusbar visible-overflow elements: 0
phone-375 #modal visible-overflow elements: 0
phone-375 .mobile-nav visible-overflow elements: 0
phone-375 document scrollWidth 375 (viewport 375)
```
