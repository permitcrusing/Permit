"""Private-process browser smoke test. Never contacts a provider."""
import os, re, tempfile, subprocess, shutil, sys
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[2]
with tempfile.TemporaryDirectory() as data:
    env={**os.environ,'LOCALAPPDATA':data,'XDG_STATE_HOME':data}
    for name in ['GITHUB_CLIENT_ID','GITHUB_CLIENT_SECRET']:env.pop(name,None)
    cmd=['node','accounts/start.mjs','--no-open'] if '--fixture' not in sys.argv else ['node','accounts/test/provider-fixture.mjs','--offline-test']
    proc=subprocess.Popen(cmd,cwd=root,env=env,stdout=subprocess.PIPE,text=True,encoding='utf-8')
    try:
        for i in range(4):
            line=proc.stdout.readline().strip()
            if line.startswith('http://127.0.0.1:'):break
        assert line.startswith('http')
        with sync_playwright() as pw:
            b=pw.chromium.launch(executable_path=os.getenv("PERMIT_CHROME"),headless=True,args=['--no-sandbox'])
            context=b.new_context(viewport={'width':1366,'height':800})
            errors=[]
            def block(route):
                url=route.request.url
                if url.startswith('http://127.0.0.1:'):route.continue_()
                elif url.startswith(('https://auth.openai.com/','https://accounts.google.com/','https://chat.qwen.ai/')):
                    route.fulfill(status=200,content_type='text/html',body='<html>Local sign-in fixture</html>')
                else:route.abort()
            context.route('**/*',block)
            page=context.new_page()
            page.on('pageerror',lambda e: errors.append(e.message))
            page.set_default_timeout(6200)
            page.goto(line)
            page.get_by_text('Сервер работает').wait_for()
            assert '#' not in page.url
            compiled=root/'target'/'release'/('relay-core.exe' if os.name=='nt' else 'relay-core')
            if compiled.exists() and '--fixture' not in sys.argv:
                page.locator('[data-cmd="/files"]').wait_for()
                page.click('[data-cmd="/files"]')
                page.locator('.msg').filter(has_text='README.md').wait_for()
                page.click('#new')
            page.click('#join')
            page.locator('#buttons .openai').wait_for()
            assert page.locator('#connect input').count()==0
            assert page.locator('[type="password"]').count()==0
            snap=os.getenv('QA_DIR')
            if snap:page.screenshot(path=snap+'/accounts.png')
            with context.expect_page() as tab:page.click('[data-login="openai"]')
            child=tab.value
            child.wait_for_url('https://auth.openai.com/**',wait_until='commit')
            from urllib.parse import urlparse,parse_qs,urlencode
            q=parse_qs(urlparse(child.url).query)
            assert q['client_id']==['dynamic_agent_client'] and q['code_challenge_method']==['S256']
            state=q['state'][0]
            callback=q['redirect_uri'][0]
            assert child.goto(callback+'?code=x&state=wrong').status==403
            child.goto(callback+'?error=access_denied&state='+state)
            page.locator('#linkerror').filter(has_text='отменён').wait_for()
            assert not page.locator('.models').count()
            page.set_viewport_size({'width':390,'height':844})
            if snap:page.screenshot(path=snap+'/mobile.png')
            assert page.locator('#connect').evaluate('(e)=>e.scrollWidth<=e.clientWidth+1')
            page.click('#dismiss')
            page.click('#topcheck')
            page.locator('.msg').filter(has_text='сервер работает').wait_for()
            page.set_viewport_size({'width':1366,'height':800})
            page.click('#add')
            with context.expect_page() as tab:page.click('[data-login="openai"]')
            child=tab.value
            child.wait_for_url('https://auth.openai.com/**',wait_until='commit')
            q=parse_qs(urlparse(child.url).query)
            assert state!=q['state'][0]
            page.click('#cancel')
            assert child.goto(callback+'?state='+q['state'][0]+'&code=x').status==403
            child.close()
            assert not errors,errors
            print('PASS desktop + mobile, no key/password form, provider popup, wrong state, denied consent, cancelled callback, diagnostics')
            if '--fixture' in sys.argv:
                from success import run_success
                run_success(page,context,errors)
            b.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
