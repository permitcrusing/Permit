const failed=location.search.includes('failed=1');
document.getElementById('result').textContent=failed?'Вход не завершён':'Аккаунт подключён';
document.getElementById('return').onclick=()=>window.close();
setTimeout(()=>window.close(),1300);
