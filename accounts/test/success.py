from urllib.parse import urlparse, parse_qs, urlencode

def run_success(page,context,errors):
    def accept(provider):
        page.click('#add')
        with context.expect_page() as pending:
            page.click(f'[data-login="{provider}"]')
        tab=pending.value
        host='auth.openai.com' if provider=='openai' else 'accounts.google.com'
        tab.wait_for_url('https://'+host+'/**',wait_until='commit')
        q=parse_qs(urlparse(tab.url).query)
        params={'code': q.get('nonce',['google'])[0]+'~'+q['code_challenge'][0], 'state':q['state'][0]}
        if provider=='openai': params['client_id']='oaiapp_fixture'
        tab.goto(q['redirect_uri'][0]+'?'+urlencode(params),wait_until='commit')
        page.locator('#connect').wait_for(state='hidden')
        page.locator(f'.models[data-id="{provider}"]').wait_for()
        if provider=='openai':
            page.click('#gotit')
            page.locator('#notice').wait_for(state='hidden')
        # A provider popup can still have focus while it finishes closing.
        page.bring_to_front()
        assert page.input_value('#provider')==provider

    def send(message,expected):
        page.fill('#prompt',message)
        assert page.input_value('#prompt')==message
        page.click('#submit')
        page.locator('.msg').last.filter(has_text=expected).wait_for()
        page.locator('#stop').wait_for(state='hidden')

    accept('openai')
    send('test','Я на связи.')
    page.click('.models[data-id="openai"] .ico')
    assert page.locator('#model option').count()==2
    page.select_option('#model','other-model')
    page.click('#update')
    page.locator('.models').filter(has_text='Model B').wait_for()
    page.on('dialog',lambda dialog:dialog.accept())
    accept('google')
    send('Google test','Ответ Gemini.')
    page.click('#add')
    with context.expect_page() as other:page.click('[data-login="qwen"]')
    other.value.wait_for_url('https://chat.qwen.ai/**',wait_until='commit')
    page.locator('.models[data-id="qwen"]').wait_for()
    send('Qwen test','Тест Qwen')
    page.reload()
    page.locator('.models[data-id="openai"]').wait_for()
    assert not page.locator('#notice').is_visible()
    page.click('.models[data-id="openai"] .ico')
    page.click('#remove')
    page.locator('.models[data-id="openai"]').wait_for(state='detached')
    assert not errors,errors
    print('PASS multi-provider success flow, user models, chat, reload and disconnect')
