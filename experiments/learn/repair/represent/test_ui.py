from pathlib import Path
from playwright.sync_api import sync_playwright
import sys, os

p = Path(sys.argv[1]).resolve()
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv("CHROME"))
    page = browser.new_page(viewport={"width": 1160, "height": 880})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(p.as_uri())

    def text(query):
        return page.locator(query).inner_text()

    page.screenshot(path=str(p.with_suffix(".png")))
    for i in range(13):
        page.locator("nav button").nth(i).click()
        assert page.locator(".hit").count() == 3 and "Verified" in text("#verdict")
        for j in range(3):
            page.locator("#facts button").nth(j).click()
            assert (
                "Counterexample" in text("#verdict")
                and page.locator(".hit").count() == 2
            )
            if "outside the board" in text("#verdict"):
                assert page.locator(".gap").count() == 0
                page.locator("#facts button").nth(j).click()
            else:
                page.locator(".gap").click()
        for query in ["#absolute", "#relative", "#cut", "#cut"]:
            page.locator(query).click()
        assert "Verified" in text("#verdict")
    page.locator("#graph summary").click()
    assert "Ablation" in text("#nodes")
    page.locator("#bars button").nth(5).click()
    assert "78" in text("#evidence")
    page.locator("#bars button").nth(6).click()
    assert "1,675" in text("#evidence")
    page.set_viewport_size(dict(width=375, height=820))
    assert page.evaluate("document.documentElement.scrollWidth") <= 375
    assert not errors, errors
    print("PASS 13 conditions, 39 challenges, toggles, revisions, mobile width")
    browser.close()
