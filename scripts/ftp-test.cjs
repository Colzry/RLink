const FtpSrv = require('../target/ftp-test/node_modules/ftp-srv');
const server = new FtpSrv({url:'ftp://127.0.0.1:'+process.argv[3],pasv_url:'127.0.0.1',pasv_min:32000,pasv_max:32020});
server.on('login',({username,password},ok,fail)=>{
  if(username===process.env.TEST_USER && password===process.env.TEST_PASS) ok({root:process.argv[2]});
  else fail(new Error('denied'));
});
server.listen();
