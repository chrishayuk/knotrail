"""Optional offline UI regression. Requires Playwright + Chromium."""

from pathlib import Path
import sys
from playwright.sync_api import sync_playwright

with sync_playwright() as tool:
    browser = tool.chromium.launch(
        executable_path=sys.argv[2] if len(sys.argv) > 2 else None
    )
    for w, h in [(1170, 940), (360, 800)]:
        page = browser.new_page(viewport=dict(width=w, height=h))
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(Path("site/index.html").resolve().as_uri())
        assert page.evaluate(
            "terms.every((t,i)=>Array.from({length:100},(_,k)=>{const x=k%10,y=Math.floor(k/10);return run(t,x,y)===[x*y,x**y,x**3+y**3][i]}).every(Boolean))"
        )
        if len(sys.argv) > 1:
            page.screenshot(path=f"{sys.argv[1]}-{w}.png", full_page=True)
        for state in ["#next", "#next", "#promote", "#next", "#promote", "#prev"]:
            page.click(state)
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
            if page.locator("#promote").get_attribute("aria-checked") == "false":
                assert page.inner_text("#work") in ["228,642", "—"]
                assert page.inner_text("#product").endswith("56")
                assert page.inner_text("#power").endswith("—")
        assert page.inner_text("#power").endswith("5,764,801")
        assert page.inner_text("#sum").endswith("855")
        page.click("summary")
        assert "repeat" in page.inner_text("#expr")
        assert not errors, errors
        page.close()
    browser.close()
